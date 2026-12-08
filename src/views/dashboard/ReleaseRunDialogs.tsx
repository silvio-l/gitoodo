// The sheets of release management that run something (rules 9 to 11): "Release abschließen" with
// the plan of its automation steps (open issues move to another release first, a version whose tag
// exists already offers its choices), the run that follows with "Erneut versuchen",
// "Überspringen" and "Release verwerfen", and the release session by hand. The release
// settings live in `ReleaseSettings.tsx`.

import { useEffect, useId, useState } from "react";
import {
  agentSessionOptions,
  sessionErrorReason,
  sessionKey,
  type AgentChoice,
  type OwnSession,
} from "../../core/agentSession";
import { AGENT_NAME, stepAgent } from "../../core/aiModels";
import { getSettings } from "../../core/api";
import {
  closedMilestone,
  currentStep,
  discardable,
  irreversibleAhead,
  releaseComplete,
  releaseCompletePreview,
  releaseRunCheck,
  releaseRunConfirmation,
  releaseRunDiscard,
  releaseRunResolve,
  releaseRunRetry,
  releaseRunSkip,
  releaseRuns,
  tagMovable,
  takenStep,
  releaseSessionStart,
  releaseSessionTask,
  type AfterRelease,
  type CompleteRequest,
  type MoveOpen,
  type Refusal,
  type ReleasePlan,
  type ReleaseRun,
  type ReleaseSessionMode,
  type ReleaseStep,
  type ReleaseStepKind,
  type RunStart,
  type StepState,
  type TagChoice,
  type TagResolution,
  type TagTaken,
} from "../../core/releaseRun";
import { releaseTemplates } from "../../core/releaseSetup";
import type { AgentKind, SessionWorkspace } from "../../core/types";
import { formatDayMonth, t, tp, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { SESSION_ERROR_KEYS } from "../agentSession/AgentSessionDialog";
import { activeSelection, readyChoices } from "../agentSession/ownSessionModel";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { Sheet, type ReleaseTarget } from "./ReleaseDialogs";
import { coreTask, knownTasks, shownTask, type KnownTask } from "./releaseText";
import "../agentSession/AgentSession.css";
import "./ReleaseView.css";

/** A release of a repository the sheets work on: its milestone. */
export interface ReleaseRef {
  readonly id: number;
  readonly title: string;
}

export const KIND_TEXT: Readonly<Record<ReleaseStepKind, MessageKey>> = {
  close_milestone: "releaseRun.kindCloseMilestone",
  notes: "releaseRun.kindNotes",
  create_tag: "releaseRun.kindCreateTag",
  create_release: "releaseRun.kindCreateRelease",
  command: "releaseRun.kindCommand",
};

const STATE_TEXT: Readonly<Record<StepState, MessageKey>> = {
  pending: "releaseRun.stepPending",
  running: "releaseRun.stepRunning",
  done: "releaseRun.stepDone",
  failed: "releaseRun.stepFailed",
  skipped: "releaseRun.stepSkipped",
};

export const PROBLEM_TEXT: Readonly<Record<string, MessageKey>> = {
  too_many: "releaseRun.problemTooMany",
  duplicate: "releaseRun.problemDuplicate",
  path: "releaseRun.problemPath",
  too_long: "releaseRun.problemTooLong",
  empty: "releaseRun.problemEmpty",
  invalid: "releaseRun.problemInvalid",
  range: "releaseRun.problemRange",
};

/** The name of a step in the window: a command by its own name, else its kind. */
export function stepName(step: ReleaseStep): string {
  if (step.kind === "command" && step.name.trim() !== "") return step.name;
  return t(KIND_TEXT[step.kind]);
}

/** The text of a refusal in the person's language. */
export function refusalText(refusal: Refusal): string {
  switch (refusal.reason) {
    case "milestone_not_found":
    case "run_not_found":
      return t("releaseRun.refusedGone");
    case "not_a_release":
      return t("releaseRun.refusedNotRelease", { title: refusal.title });
    case "closed":
      return t("releaseRun.refusedClosed", { title: refusal.title });
    case "bad_version":
      return t("releaseRun.refusedVersion", { message: refusal.message });
    case "bad_commit":
      return t("releaseRun.refusedCommit", { message: refusal.message });
    case "bad_target":
      return t("releaseRun.refusedTarget", { message: refusal.message });
    case "invalid_steps":
      return t("releaseRun.refusedSteps");
    case "already_completed":
      return t("releaseRun.refusedDone");
    case "no_base":
      return t("releaseRun.refusedNoBase", { message: refusal.message });
    case "needs_confirmation":
      return t("releaseRun.refusedConfirm");
    case "busy":
      return t("releaseRun.refusedBusy");
    case "not_retryable":
      return t("releaseRun.refusedRetry", { message: refusal.message });
    case "open_issues":
      return tp("releaseRun.openHead", refusal.open.length);
    case "tag_taken":
      return takenText(refusal.taken);
    case "missing_rights":
      return t("releaseRun.refusedRights", {
        rights: refusal.rights
          .map((r) =>
            r.key === "rights.releases"
              ? t("releaseRun.rightReleases")
              : t("releaseRun.rightIssues"),
          )
          .join(", "),
      });
  }
}

/** A commit as people read it: its first seven characters. */
function shortSha(sha: string): string {
  return sha.slice(0, 7);
}

/**
 * A taken tag in one plain sentence: "v1.5.0 exists already – made on 16 Nov, 350 commits older
 * than the current state." Commits only in the tooltip ([`TagFacts`]).
 */
export function takenText(taken: TagTaken): string {
  const at = taken.date === null ? Number.NaN : Date.parse(taken.date);
  const date = Number.isNaN(at) ? null : formatDayMonth(new Date(at));
  const behind = taken.behind ?? 0;
  const tag = taken.tag;
  if (behind > 0) {
    return date === null
      ? tp("releaseRun.takenBehind", behind, { tag })
      : tp("releaseRun.takenDated", behind, { tag, date });
  }
  return date === null
    ? t("releaseRun.takenOther", { tag })
    : t("releaseRun.takenDatedOther", { tag, date });
}

/** What is known about a taken tag: the sentence, the commits on hover, its release if any. */
function TagFacts({ taken, testId }: { readonly taken: TagTaken; readonly testId: string }) {
  return (
    <div className="release-taken" role="status" data-testid={testId}>
      <p
        className="release-taken__text"
        title={t("releaseRun.takenShas", {
          tag: taken.tag,
          commit: shortSha(taken.commit),
          wanted: shortSha(taken.wanted),
        })}
        data-testid={`${testId}-text`}
      >
        <bdi>{takenText(taken)}</bdi>
      </p>
      {taken.release !== null && (
        <p className="release-taken__release" data-testid={`${testId}-release`}>
          <bdi>
            {t(taken.release.draft ? "releaseRun.takenDraft" : "releaseRun.takenReleased", {
              tag: taken.tag,
            })}
          </bdi>{" "}
          <a
            data-testid={`${testId}-link`}
            className="release-run__link"
            href={taken.release.html_url}
            target="_blank"
            rel="noreferrer"
          >
            {t("releaseRun.takenRelease")}
            <Icon name="external" />
          </a>
        </p>
      )}
    </div>
  );
}

/**
 * What a planned step needs beyond its name: the command it runs or the changelog it writes. The
 * rest says the name already; the core's summary shows on hover.
 */
function stepDetail(step: ReleaseStep): string | null {
  if (step.kind === "command") return step.command;
  if (step.kind === "notes" && step.changelog != null && step.changelog !== "")
    return step.changelog;
  return null;
}

/** A list that never reorders with a key per entry. */
function keyed<T>(list: readonly T[]): { readonly key: string; readonly value: T }[] {
  const out: { key: string; value: T }[] = [];
  for (const value of list) out.push({ key: `entry-${String(out.length)}`, value });
  return out;
}

/** The key of a move choice in the radio group. */
function moveKey(move: MoveOpen): string {
  return move.to === "milestone" ? `m${String(move.id)}` : "next";
}

type Preview =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly key: string }
  | {
      readonly state: "plan";
      readonly key: string;
      readonly plan: ReleasePlan;
      readonly token: string | null;
    }
  | { readonly state: "refused"; readonly key: string; readonly refusal: Refusal };

/**
 * "Release abschließen" (rules 9, 10): the version, what the steps will do (the irreversible ones
 * marked, the notes on demand), and with open issues where they go. "Abschließen" confirms exactly
 * the plan shown; the run goes on in the background and `onStarted` hands it to its sheet.
 */
export function ReleaseCompleteDialog({
  target,
  release,
  autopilot = null,
  next = null,
  onStarted,
  onClose,
}: {
  readonly target: ReleaseTarget;
  readonly release: ReleaseRef;
  /**
   * The repository's autopilot now: "active" offers "Danach" (pause, the default, or go on),
   * "paused" says that it stays paused; `null` (only read, unknown) shows neither.
   */
  readonly autopilot?: "active" | "paused" | null;
  /** The release that becomes the next one; `null`: none, the autopilot then takes every issue. */
  readonly next?: string | null;
  /** The run started; `after` is the choice sent, absent when none was offered. */
  readonly onStarted: (run: ReleaseRun, after: AfterRelease | undefined) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [after, setAfter] = useState<AfterRelease>("pause");
  const [version, setVersion] = useState(release.title);
  const [asked, setAsked] = useState(release.title);
  const [move, setMove] = useState<MoveOpen | null>(null);
  const [answer, setAnswer] = useState<Preview>({ state: "loading" });
  // The open issues and targets of the first refusal stay, so the choice does not vanish.
  const [open, setOpen] = useState<Extract<Refusal, { reason: "open_issues" }> | null>(null);
  // The taken tag of the version asked first, so its choices stay while one is tried.
  const [taken, setTaken] = useState<{
    readonly version: string;
    readonly refusal: Extract<Refusal, { reason: "tag_taken" }>;
  } | null>(null);
  const [tagChoice, setTagChoice] = useState<TagChoice | null>(null);
  const [moveAsked, setMoveAsked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // The version is asked again shortly after the typing stops.
  useEffect(() => {
    const timer = setTimeout(() => {
      setAsked(version.trim());
    }, 400);
    return () => {
      clearTimeout(timer);
    };
  }, [version]);

  const request: CompleteRequest = {
    milestone: release.id,
    version: asked,
    ...(move === null ? {} : { move_open: move }),
    ...(tagChoice === null ? {} : { tag: tagChoice }),
  };
  const requestKey = JSON.stringify(request);

  useEffect(() => {
    let live = true;
    const asking = JSON.parse(requestKey) as CompleteRequest;
    releaseCompletePreview(target.accountId, target.fullName, asking).then(
      (got) => {
        if (!live) return;
        if (got.outcome === "plan") {
          setAnswer({ state: "plan", key: requestKey, plan: got.plan, token: got.token });
        } else {
          if (got.refusal.reason === "open_issues") setOpen(got.refusal);
          if (got.refusal.reason === "tag_taken") {
            const refusal = got.refusal;
            setTaken((was) =>
              was !== null && was.version === asking.version
                ? {
                    version: was.version,
                    refusal: { ...refusal, next: was.refusal.next ?? refusal.next },
                  }
                : { version: asking.version, refusal },
            );
          }
          setAnswer({ state: "refused", key: requestKey, refusal: got.refusal });
        }
      },
      () => {
        if (live) setAnswer({ state: "failed", key: requestKey });
      },
    );
    return () => {
      live = false;
    };
  }, [target.accountId, target.fullName, requestKey]);

  // An answer to an earlier request counts as still loading.
  const preview: Preview =
    answer.state !== "loading" && answer.key === requestKey ? answer : { state: "loading" };

  const submit = () => {
    if (busy || preview.state !== "plan") return;
    if (tagChoice === "replace" && !moveAsked) {
      setMoveAsked(true);
      return;
    }
    setBusy(true);
    setError(null);
    // Without the choice the core pauses an autopilot that is on (its default).
    const chosen = autopilot === "active" ? after : undefined;
    releaseComplete(target.accountId, target.fullName, request, preview.token, chosen).then(
      (answer) => {
        if (answer.outcome === "started") {
          onStarted(answer.run, chosen);
          return;
        }
        setBusy(false);
        setError(refusalText(answer.refusal));
      },
      () => {
        setBusy(false);
        setError(t("releaseRun.actionFailed"));
      },
    );
  };

  const plan = preview.state === "plan" ? preview.plan : null;
  const refusal =
    preview.state === "refused" &&
    preview.refusal.reason !== "open_issues" &&
    preview.refusal.reason !== "tag_taken"
      ? preview.refusal
      : null;
  // The choices of a taken tag show while its version or the proposed next one is asked.
  const tagPanel =
    taken !== null && (asked === taken.version || asked === taken.refusal.next) ? taken : null;
  const pickTag = (choice: "next" | TagChoice) => {
    if (taken === null) return;
    setMoveAsked(false);
    if (choice === "next") {
      if (taken.refusal.next === null) return;
      setTagChoice(null);
      setVersion(taken.refusal.next);
      setAsked(taken.refusal.next);
      return;
    }
    setTagChoice(choice);
    setVersion(taken.version);
    setAsked(taken.version);
  };
  const tagChecked =
    tagPanel === null
      ? null
      : asked === tagPanel.refusal.next && tagChoice === null
        ? "next"
        : asked === tagPanel.version
          ? tagChoice
          : null;
  const choices: { readonly key: string; readonly move: MoveOpen; readonly label: string }[] =
    open === null
      ? []
      : [
          ...open.targets
            .filter((m) => m.id !== release.id)
            .map((m) => ({
              key: `m${String(m.id)}`,
              move: { to: "milestone", id: m.id } as const,
              label: t("releaseRun.moveTo", { title: m.title }),
            })),
          { key: "next", move: { to: "next_label" } as const, label: t("releaseRun.moveNext") },
        ];

  return (
    <Sheet
      testId="release-complete-dialog"
      busy={busy}
      titleId={`${ids}-title`}
      wide
      onClose={onClose}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          <bdi>{t("releaseRun.completeTitle", { title: release.title })}</bdi>
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        <label className="label-dialog__field" htmlFor={`${ids}-version`}>
          {t("releaseRun.versionField")}
        </label>
        <Input
          id={`${ids}-version`}
          value={version}
          dir="ltr"
          disabled={busy}
          autoComplete="off"
          aria-describedby={`${ids}-version-hint`}
          onChange={(event) => {
            setVersion(event.target.value);
            setTagChoice(null);
            setMoveAsked(false);
          }}
          data-testid="release-complete-version"
        />
        <p className="label-dialog__hint release-dialog__after-input" id={`${ids}-version-hint`}>
          {plan !== null &&
            version.trim() === plan.version &&
            t("releaseRun.versionHint", { tag: plan.tag })}
        </p>
        {open !== null && (
          <fieldset className="release-choice" disabled={busy} data-testid="release-complete-open">
            <legend className="label-dialog__field">
              {tp("releaseRun.openHead", open.open.length)}
            </legend>
            <ul className="release-run__open">
              {open.open.map((issue) => (
                <li key={issue.number}>
                  <span className="release-row__number">#{issue.number}</span>{" "}
                  <bdi>{issue.title}</bdi>
                </li>
              ))}
            </ul>
            {choices.map((choice) => (
              <label key={choice.key} className="release-choice__option">
                <input
                  type="radio"
                  name={`${ids}-move`}
                  checked={move !== null && moveKey(move) === choice.key}
                  onChange={() => {
                    setMove(choice.move);
                  }}
                  data-testid={`release-complete-move-${choice.key}`}
                />
                <span className="release-choice__name">
                  <bdi>{choice.label}</bdi>
                </span>
              </label>
            ))}
          </fieldset>
        )}
        {tagPanel !== null && (
          <fieldset className="release-choice" disabled={busy} data-testid="release-complete-taken">
            <legend className="visually-hidden">{t("releaseRun.takenHow")}</legend>
            <TagFacts taken={tagPanel.refusal.taken} testId="release-complete-taken-facts" />
            {tagPanel.refusal.next !== null && (
              <TagOption
                name={`${ids}-tag`}
                checked={tagChecked === "next"}
                label={t("releaseRun.takenNext", { version: tagPanel.refusal.next })}
                hint={t("releaseRun.takenNextHint", { version: tagPanel.refusal.next })}
                onPick={() => {
                  pickTag("next");
                }}
                testId="release-complete-tag-next"
              />
            )}
            {tagMovable(tagPanel.refusal.taken) && (
              <>
                <TagOption
                  name={`${ids}-tag`}
                  checked={tagChecked === "use_existing"}
                  label={t("releaseRun.takenExisting")}
                  hint={t("releaseRun.takenExistingHint")}
                  onPick={() => {
                    pickTag("use_existing");
                  }}
                  testId="release-complete-tag-existing"
                />
                <TagOption
                  name={`${ids}-tag`}
                  checked={tagChecked === "replace"}
                  label={t("releaseRun.takenMove")}
                  hint={t("releaseRun.takenMoveHint")}
                  onPick={() => {
                    pickTag("replace");
                  }}
                  testId="release-complete-tag-move"
                />
              </>
            )}
            {tagPanel.refusal.next === null && !tagMovable(tagPanel.refusal.taken) && (
              <p className="label-dialog__hint">{t("releaseRun.takenNoNext")}</p>
            )}
          </fieldset>
        )}
        {preview.state === "loading" && (
          <p className="label-dialog__hint" role="status" data-testid="release-complete-loading">
            {t("releaseRun.planLoading")}
          </p>
        )}
        {preview.state === "failed" && (
          <ErrorBar message={t("releaseRun.previewFailed")} testId="release-complete-failed" />
        )}
        {refusal !== null && (
          <ErrorBar message={refusalText(refusal)} testId="release-complete-refused" />
        )}
        {plan !== null && <PlanSteps plan={plan} />}
        {autopilot === "active" && (
          <fieldset className="release-choice" disabled={busy} data-testid="release-complete-after">
            <legend className="label-dialog__field">{t("releaseRun.afterHead")}</legend>
            <TagOption
              name={`${ids}-after`}
              checked={after === "pause"}
              label={t("releaseRun.afterPause")}
              hint={t("releaseRun.afterPauseHint")}
              onPick={() => {
                setAfter("pause");
              }}
              testId="release-complete-after-pause"
            />
            <TagOption
              name={`${ids}-after`}
              checked={after === "continue"}
              label={
                next === null
                  ? t("releaseRun.afterContinueAll")
                  : t("releaseRun.afterContinue", { next })
              }
              hint={t("releaseRun.afterContinueHint", { title: release.title })}
              onPick={() => {
                setAfter("continue");
              }}
              testId="release-complete-after-continue"
            />
          </fieldset>
        )}
        {autopilot === "paused" && (
          <p className="label-dialog__hint" data-testid="release-complete-after-paused">
            {t("releaseRun.afterPaused")}
          </p>
        )}
        {error !== null && <ErrorBar message={error} testId="release-complete-error" />}
        <p className="visually-hidden" role="status">
          {busy ? t("releaseRun.completeBusy") : ""}
        </p>
        {moveAsked && tagPanel !== null && (
          <MoveConfirm
            id={`${ids}-move-confirm`}
            tag={tagPanel.refusal.taken.tag}
            busy={busy}
            onCancel={() => {
              setMoveAsked(false);
            }}
            onGo={submit}
          />
        )}
        <div className="label-dialog__actions">
          <Button
            variant="secondary"
            busy={busy}
            onClick={onClose}
            data-testid="release-complete-cancel"
          >
            {t("releaseRun.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            busy={busy}
            disabled={plan === null || version.trim() !== asked || moveAsked}
            data-testid="release-complete-submit"
          >
            {busy ? t("releaseRun.completeBusy") : t("releaseRun.completeSubmit")}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

/** One way on from a taken tag, as a radio with its consequence below. */
function TagOption({
  name,
  checked,
  label,
  hint,
  onPick,
  testId,
}: {
  readonly name: string;
  readonly checked: boolean;
  readonly label: string;
  readonly hint: string;
  readonly onPick: () => void;
  readonly testId: string;
}) {
  return (
    <label className="release-choice__option">
      <input type="radio" name={name} checked={checked} onChange={onPick} data-testid={testId} />
      <span className="release-choice__name">
        <bdi>{label}</bdi>
      </span>
      <span className="release-choice__hint">
        <bdi>{hint}</bdi>
      </span>
    </label>
  );
}

/** Brings a confirmation that just opened into view in a scrolled sheet. */
function reveal(node: HTMLElement | null): void {
  node?.scrollIntoView({ block: "nearest" });
}

/** "Tag v1.5.0 verschieben?": moving a tag replaces the old one, so it asks once more. */
function MoveConfirm({
  id,
  tag,
  busy,
  extra,
  onCancel,
  onGo,
}: {
  readonly id: string;
  readonly tag: string;
  readonly busy: boolean;
  readonly extra?: string | undefined;
  readonly onCancel: () => void;
  readonly onGo: () => void;
}) {
  return (
    <div
      className="release-run__confirm"
      role="alertdialog"
      aria-labelledby={id}
      ref={reveal}
      data-testid="release-move-confirm"
    >
      <p className="label-dialog__field" id={id}>
        <bdi>{t("releaseRun.moveTitle", { tag })}</bdi>
      </p>
      <p className="label-dialog__text" data-testid="release-move-text">
        <bdi>{t("releaseRun.moveText", { tag })}</bdi>
        {extra === undefined ? null : <> {extra}</>}
      </p>
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={onCancel}
          data-testid="release-move-cancel"
        >
          {t("releaseRun.cancel")}
        </Button>
        <Button variant="primary" busy={busy} onClick={onGo} data-testid="release-move-go">
          {t("releaseRun.moveGo")}
        </Button>
      </div>
    </div>
  );
}

/** The plan's steps in order, irreversible ones marked; the notes behind a disclosure. */
function PlanSteps({ plan }: { readonly plan: ReleasePlan }) {
  return (
    <div className="release-run__plan" data-testid="release-complete-plan">
      <p className="label-dialog__field">{t("releaseRun.stepsHead")}</p>
      {plan.steps.length === 0 ? (
        <p className="label-dialog__hint">{t("releaseRun.noSteps")}</p>
      ) : (
        <ol className="release-run__steps">
          {keyed(plan.steps).map(({ key, value: planned }, i) => (
            <li
              key={key}
              className="release-run__step"
              data-testid={`release-complete-step-${String(i)}`}
            >
              <span className="release-run__step-name" title={planned.summary}>
                {stepName(planned.step)}
              </span>
              {planned.irreversible && (
                <span
                  className="release-run__badge"
                  data-testid={`release-complete-irreversible-${String(i)}`}
                >
                  {t("releaseRun.irreversible")}
                </span>
              )}
              {stepDetail(planned.step) !== null && (
                <code className="release-run__step-detail" dir="ltr">
                  {stepDetail(planned.step)}
                </code>
              )}
            </li>
          ))}
        </ol>
      )}
      {plan.notes.trim() !== "" && (
        <details className="release-run__notes">
          <summary data-testid="release-complete-notes">
            {t("releaseRun.notesShow")} · {tp("releaseRun.items", plan.items.length)}
          </summary>
          <pre dir="auto" data-testid="release-complete-notes">
            {plan.notes}
          </pre>
        </details>
      )}
      {plan.needs_confirmation && (
        <p className="label-dialog__hint" data-testid="release-complete-confirm-hint">
          {t("releaseRun.confirmHint")}
        </p>
      )}
    </div>
  );
}

/** How often an open run sheet reads the run again. */
const RUN_POLL_MS = 1500;

/** A step decision waiting for the confirmation of the irreversible steps it leads into. */
interface Pending {
  readonly step: number;
  readonly skip: boolean;
  readonly steps: readonly ReleaseStep[];
  /** Going on at a taken tag with this choice instead of a plain retry. */
  readonly resolution?: TagResolution;
}

/** Steps that make or change the tag: their failure may be a taken tag. */
function touchesTag(step: ReleaseStep): boolean {
  return step.kind === "create_tag" || step.kind === "create_release";
}

/**
 * The run of a completed release: every step with its state and result, the output and the link
 * on demand, and at a failed step "Erneut versuchen" or "Überspringen". A step that met the
 * version's tag on another commit offers the next free version, the existing tag or moving it
 * instead of a retry that cannot help. Going on into steps that cannot be undone asks first and
 * names them. A failed or waiting run can be discarded; the forge keeps what it did.
 */
export function ReleaseRunDialog({
  run: initial,
  onChanged,
  onDiscarded,
  onClose,
}: {
  readonly run: ReleaseRun;
  /** The run moved on; the panel reads its rows again. */
  readonly onChanged: () => void;
  /** The run was discarded and is gone from the list. */
  readonly onDiscarded: (run: ReleaseRun) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [run, setRun] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);
  const [discarding, setDiscarding] = useState(false);
  const [reopen, setReopen] = useState(false);
  const settled = run.status === "done" || run.status === "failed";
  const taken = takenStep(run);

  // A tag or release step that failed before Gitoodo knew taken tags: look at the forge once.
  const failedAt = run.status === "failed" ? run.steps[currentStep(run)] : undefined;
  const unchecked =
    failedAt !== undefined && touchesTag(failedAt.step) && failedAt.conflict == null;
  useEffect(() => {
    if (!unchecked) return undefined;
    let live = true;
    releaseRunCheck(run.id).then(
      (got) => {
        if (live && got.outcome === "changed") setRun(got.run);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [run.id, unchecked]);

  useEffect(() => {
    if (settled) return undefined;
    let live = true;
    const timer = setInterval(() => {
      releaseRuns(run.event.account, run.event.repo).then(
        (runs) => {
          const found = runs.find((r) => r.id === run.id);
          if (live && found !== undefined) setRun(found);
        },
        () => undefined,
      );
    }, RUN_POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [run.id, run.event.account, run.event.repo, settled]);

  const answered = (answer: RunStart) => {
    setBusy(false);
    setPending(null);
    if (answer.outcome === "started") {
      setRun(answer.run);
      onChanged();
    } else {
      setError(refusalText(answer.refusal));
    }
  };

  const go = (step: number, skip: boolean, token: string | null, resolution?: TagResolution) => {
    setBusy(true);
    setError(null);
    const asked =
      resolution !== undefined
        ? releaseRunResolve(run.id, step, resolution, token)
        : skip
          ? releaseRunSkip(run.id, step, token)
          : releaseRunRetry(run.id, step, token);
    asked.then(answered, () => {
      setBusy(false);
      setError(t("releaseRun.actionFailed"));
    });
  };

  /** Going on at a taken tag always confirms: it changes the version or the tag. */
  const resolve = (step: number, resolution: TagResolution) => {
    setDiscarding(false);
    setPending({ step, skip: false, steps: irreversibleAhead(run, step), resolution });
  };

  const discard = () => {
    setBusy(true);
    setError(null);
    releaseRunDiscard(run.id, reopen && taken !== null && closedMilestone(run)).then(
      (got) => {
        setBusy(false);
        if (got.outcome === "changed") {
          onDiscarded(got.run);
        } else {
          setError(refusalText(got.refusal));
        }
      },
      () => {
        setBusy(false);
        setError(t("releaseRun.actionFailed"));
      },
    );
  };

  const decide = (step: number, skip: boolean) => {
    const steps = irreversibleAhead(run, skip ? step + 1 : step);
    if (steps.length === 0) {
      go(step, skip, null);
      return;
    }
    setPending({ step, skip, steps });
  };

  const confirm = () => {
    if (pending === null) return;
    setBusy(true);
    releaseRunConfirmation(run.id).then(
      (token) => {
        go(pending.step, pending.skip, token, pending.resolution);
      },
      () => {
        setBusy(false);
        setError(t("releaseRun.actionFailed"));
      },
    );
  };

  const done = run.steps.filter((s) => s.state === "done").map((s) => s.step);
  // What a discard leaves on the forge besides the closed milestone, which gets its own line.
  const kept = done.filter((s) => s.kind !== "close_milestone");
  const canReopen = taken !== null && closedMilestone(run);

  return (
    <Sheet testId="release-run-dialog" busy={busy} titleId={`${ids}-title`} wide onClose={onClose}>
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        <bdi>{t("releaseRun.runTitle", { version: run.event.version })}</bdi>
      </h2>
      <p className="release-dialog__repo">{run.event.repo}</p>
      {run.status === "failed" && done.length > 0 && (
        <p className="label-dialog__hint" data-testid="release-run-done-so-far">
          {t("releaseRun.doneSoFar", { steps: done.map(stepName).join(", ") })}
        </p>
      )}
      <ol className="release-run__steps" aria-live="polite">
        {keyed(run.steps).map(({ key, value: step }, i) => (
          <li
            key={key}
            className={`release-run__step release-run__step--${step.state}`}
            data-testid={`release-run-step-${String(i)}`}
          >
            <span className="release-run__mark" aria-hidden="true">
              {step.state === "done" ? (
                <Icon name="check" />
              ) : step.state === "failed" ? (
                <Icon name="close" />
              ) : null}
            </span>
            <span
              className="release-run__step-name"
              title={step.state === "failed" || step.result === "" ? undefined : step.result}
            >
              {stepName(step.step)}
            </span>
            <span className="release-run__state" data-testid={`release-run-state-${String(i)}`}>
              {t(STATE_TEXT[step.state])}
            </span>
            {step.state === "failed" && step.conflict != null && (
              <TagFacts taken={step.conflict.taken} testId={`release-run-taken-${String(i)}`} />
            )}
            {step.result !== "" && step.state === "failed" && step.conflict == null && (
              <span className="release-run__step-detail">
                <bdi>{step.result}</bdi>
              </span>
            )}
            {(step.output ?? "") !== "" && step.state === "failed" && (
              <details className="release-run__output">
                <summary data-testid={`release-run-output-${String(i)}`}>
                  {t("releaseRun.output")}
                </summary>
                <pre dir="ltr">{step.output}</pre>
              </details>
            )}
            {step.link != null && step.link !== "" && (
              <a
                className="release-run__link"
                href={step.link}
                target="_blank"
                rel="noreferrer"
                data-testid={`release-run-link-${String(i)}`}
              >
                {t("releaseRun.openLink")}
                <Icon name="external" />
              </a>
            )}
            {step.state === "failed" &&
              pending === null &&
              !discarding &&
              step.conflict != null && (
                <span className="release-run__actions">
                  {step.conflict.next !== null && (
                    <Button
                      variant="primary"
                      busy={busy}
                      onClick={() => {
                        if (step.conflict?.next == null) return;
                        resolve(i, { choice: "next_version", version: step.conflict.next });
                      }}
                      data-testid={`release-run-next-${String(i)}`}
                    >
                      <bdi>{t("releaseRun.takenNext", { version: step.conflict.next })}</bdi>
                    </Button>
                  )}
                  {tagMovable(step.conflict.taken) && (
                    <>
                      <Button
                        variant="secondary"
                        busy={busy}
                        title={t("releaseRun.takenExistingHint")}
                        onClick={() => {
                          resolve(i, { choice: "use_existing" });
                        }}
                        data-testid={`release-run-existing-${String(i)}`}
                      >
                        {t("releaseRun.takenExisting")}
                      </Button>
                      <Button
                        variant="secondary"
                        busy={busy}
                        title={t("releaseRun.takenMoveHint")}
                        onClick={() => {
                          resolve(i, { choice: "replace" });
                        }}
                        data-testid={`release-run-move-${String(i)}`}
                      >
                        {t("releaseRun.takenMove")}
                      </Button>
                    </>
                  )}
                  <Button
                    variant="secondary"
                    busy={busy}
                    onClick={() => {
                      decide(i, true);
                    }}
                    data-testid={`release-run-skip-${String(i)}`}
                  >
                    {t("releaseRun.skip")}
                  </Button>
                </span>
              )}
            {step.state === "failed" &&
              pending === null &&
              !discarding &&
              step.conflict == null && (
                <span className="release-run__actions">
                  <Button
                    variant="secondary"
                    busy={busy}
                    onClick={() => {
                      decide(i, true);
                    }}
                    data-testid={`release-run-skip-${String(i)}`}
                  >
                    {t("releaseRun.skip")}
                  </Button>
                  <Button
                    variant="primary"
                    busy={busy}
                    onClick={() => {
                      decide(i, false);
                    }}
                    data-testid={`release-run-retry-${String(i)}`}
                  >
                    {t("releaseRun.retry")}
                  </Button>
                </span>
              )}
          </li>
        ))}
      </ol>
      {pending?.resolution?.choice === "replace" && taken !== null && (
        <MoveConfirm
          id={`${ids}-confirm`}
          tag={taken.taken.tag}
          busy={busy}
          extra={
            pending.steps.length === 0
              ? undefined
              : t("releaseRun.confirmText", { steps: pending.steps.map(stepName).join(", ") })
          }
          onCancel={() => {
            setPending(null);
          }}
          onGo={confirm}
        />
      )}
      {pending !== null && pending.resolution?.choice !== "replace" && (
        <div
          className="release-run__confirm"
          role="alertdialog"
          aria-labelledby={`${ids}-confirm`}
          data-testid="release-run-confirm-dialog"
        >
          <p className="label-dialog__field" id={`${ids}-confirm`}>
            {t("releaseRun.confirmTitle")}
          </p>
          <p className="label-dialog__text" data-testid="release-run-confirm-text">
            {t("releaseRun.confirmText", { steps: pending.steps.map(stepName).join(", ") })}
          </p>
          <div className="label-dialog__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                setPending(null);
              }}
              data-testid="release-run-confirm-cancel"
            >
              {t("releaseRun.cancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              onClick={confirm}
              data-testid="release-run-confirm"
            >
              {t("releaseRun.confirmGo")}
            </Button>
          </div>
        </div>
      )}
      {discarding && (
        <div
          className="release-run__confirm"
          role="alertdialog"
          aria-labelledby={`${ids}-discard`}
          data-testid="release-run-discard-confirm"
          ref={reveal}
        >
          <p className="label-dialog__field" id={`${ids}-discard`}>
            <bdi>{t("releaseRun.discardTitle", { version: run.event.version })}</bdi>
          </p>
          <p className="label-dialog__text" data-testid="release-run-discard-text">
            {t("releaseRun.discardText")}
          </p>
          {closedMilestone(run) && !(canReopen && reopen) && (
            <p className="label-dialog__text" data-testid="release-run-discard-milestone">
              <bdi>{t("releaseRun.discardMilestone", { title: run.event.milestone.title })}</bdi>
            </p>
          )}
          {kept.length > 0 && (
            <p className="label-dialog__text" data-testid="release-run-discard-kept">
              {t("releaseRun.discardKeeps", { steps: kept.map(stepName).join(", ") })}
            </p>
          )}
          {canReopen && (
            <label className="label-dialog__label label-dialog__check release-run__reopen">
              <input
                type="checkbox"
                checked={reopen}
                disabled={busy}
                onChange={(event) => {
                  setReopen(event.target.checked);
                }}
                data-testid="release-run-discard-reopen"
              />
              <span>
                <bdi>{t("releaseRun.discardReopen", { title: run.event.milestone.title })}</bdi>
                <span className="release-choice__hint"> {t("releaseRun.discardReopenHint")}</span>
              </span>
            </label>
          )}
          <div className="label-dialog__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                setDiscarding(false);
              }}
              data-testid="release-run-discard-cancel"
            >
              {t("releaseRun.cancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              onClick={discard}
              data-testid="release-run-discard-go"
            >
              {t("releaseRun.discardGo")}
            </Button>
          </div>
        </div>
      )}
      {error !== null && <ErrorBar message={error} testId="release-run-error" />}
      <div className="label-dialog__actions">
        {discardable(run) && !discarding && pending === null && (
          <Button
            variant="secondary"
            className="release-run__discard"
            busy={busy}
            onClick={() => {
              setDiscarding(true);
              setReopen(false);
            }}
            data-testid="release-run-discard"
          >
            {t("releaseRun.discard")}
          </Button>
        )}
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid="release-run-close">
          {t("releaseRun.close")}
        </Button>
      </div>
    </Sheet>
  );
}

/**
 * The release session by hand (rule 11): a coding agent on the repository's release task, or the
 * person's own shell, in the working copy or a fresh worktree. Version, issues and notes come
 * along; the started session opens in the repository's work area.
 */
export function ReleaseSessionDialog({
  target,
  release,
  onStarted,
  onClose,
}: {
  readonly target: ReleaseTarget;
  readonly release: ReleaseRef;
  readonly onStarted: (session: OwnSession) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [workspace, setWorkspace] = useState<SessionWorkspace>("local_copy");
  const [choices, setChoices] = useState<readonly AgentChoice[] | null>(null);
  const [inApp, setInApp] = useState(true);
  const [lastAgent, setLastAgent] = useState<AgentKind | undefined>(undefined);
  const [chatAgent, setChatAgent] = useState<AgentKind>("claude_code");
  const [picked, setPicked] = useState<AgentKind | "terminal" | null>(null);
  const [task, setTask] = useState<string | null>(null);
  const [known, setKnown] = useState<readonly KnownTask[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const status = useDispatcherStatus().reply;

  useEffect(() => {
    let live = true;
    const key = sessionKey(target.accountId, target.fullName);
    Promise.all([
      agentSessionOptions(),
      getSettings().catch(() => null),
      releaseSessionTask(target.accountId, target.fullName).catch(() => null),
      releaseTemplates().catch(() => null),
    ]).then(
      ([options, settings, own, templates]) => {
        if (!live) return;
        setChoices(options.agents);
        setInApp(options.in_app);
        setLastAgent(settings?.ai?.session?.agents?.[key]);
        setChatAgent(settings === null ? "claude_code" : stepAgent(settings.ai, "chat"));
        // The core's own tasks show in the app's language and go back to it unchanged.
        const tasks = own === null ? [] : knownTasks(own.default_task, templates);
        setKnown(tasks);
        setTask(shownTask(own?.task ?? "", tasks));
      },
      () => {
        if (live) setChoices([]);
      },
    );
    return () => {
      live = false;
    };
  }, [target.accountId, target.fullName]);

  const agents = choices === null ? [] : readyChoices(choices, status);
  const selected =
    choices === null
      ? { plain: false, agent: null }
      : activeSelection({
          ready: agents.map((c) => c.kind),
          offerTerminal: true,
          picked,
          last: lastAgent,
          chat: chatAgent,
        });
  const mode: ReleaseSessionMode = selected.plain ? "terminal" : "agent";
  const agent = selected.agent;

  const start = () => {
    if (busy || !inApp) return;
    setBusy(true);
    setError(null);
    releaseSessionStart(
      target.accountId,
      target.fullName,
      release.id,
      mode,
      workspace,
      mode === "agent" ? agent : null,
      mode === "agent" && task !== null && task.trim() !== "" ? coreTask(task, known) : null,
    ).then(onStarted, (err: unknown) => {
      setBusy(false);
      const reason = sessionErrorReason(err);
      setError(
        reason === null
          ? t("agentSession.errUnknown")
          : t(SESSION_ERROR_KEYS[reason], { agent: AGENT_NAME[agent ?? "claude_code"] }),
      );
    });
  };

  return (
    <Sheet
      testId="release-session-dialog"
      busy={busy}
      titleId={`${ids}-title`}
      wide
      onClose={onClose}
    >
      <form
        className="agent-session-dialog"
        onSubmit={(event) => {
          event.preventDefault();
          start();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          <bdi>{t("releaseRun.sessionTitle", { title: release.title })}</bdi>
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        {!inApp && (
          <p className="label-dialog__hint" data-testid="release-session-store">
            {t("releaseRun.sessionStore")}
          </p>
        )}
        <div className="agent-session-dialog__field">
          <label className="agent-session-dialog__legend" htmlFor={`${ids}-with`}>
            {t("releaseRun.sessionHow")}
          </label>
          <select
            id={`${ids}-with`}
            className="input agent-session-dialog__select"
            value={mode === "terminal" ? "terminal" : (agent ?? "")}
            disabled={busy || !inApp}
            aria-describedby={`${ids}-with-hint`}
            onChange={(event) => {
              const value = event.target.value;
              setPicked(value === "terminal" ? "terminal" : (value as AgentKind));
            }}
            data-testid="release-session-with"
          >
            {mode === "agent" && agent === null && <option value="" disabled />}
            {agents.map((c) => (
              <option key={c.kind} value={c.kind} data-testid={`release-session-agent-${c.kind}`}>
                {AGENT_NAME[c.kind]}
              </option>
            ))}
            <option value="terminal" data-testid="release-session-terminal">
              {t("releaseRun.modeTerminal")}
            </option>
          </select>
          <p
            className="agent-session-dialog__field-hint"
            id={`${ids}-with-hint`}
            data-testid="release-session-with-hint"
          >
            {t(mode === "agent" ? "releaseRun.modeAgentHint" : "releaseRun.modeTerminalHint")}
          </p>
        </div>
        <div className="agent-session-dialog__field">
          <label className="agent-session-dialog__legend" htmlFor={`${ids}-workspace`}>
            {t("releaseRun.sessionWhere")}
          </label>
          <select
            id={`${ids}-workspace`}
            className="input agent-session-dialog__select"
            value={workspace}
            disabled={busy || !inApp}
            aria-describedby={`${ids}-workspace-hint`}
            onChange={(event) => {
              setWorkspace(event.target.value as SessionWorkspace);
            }}
            data-testid="release-session-workspace"
          >
            <option value="local_copy" data-testid="release-session-local_copy">
              {t("agentSession.localCopy")}
            </option>
            <option value="worktree" data-testid="release-session-worktree">
              {t("agentSession.worktree")}
            </option>
          </select>
          <p
            className="agent-session-dialog__field-hint"
            id={`${ids}-workspace-hint`}
            data-testid="release-session-workspace-hint"
          >
            {t(
              workspace === "local_copy"
                ? "agentSession.localCopyHint"
                : "agentSession.worktreeHint",
            )}
          </p>
        </div>
        {mode === "agent" && task !== null && (
          <>
            <label className="label-dialog__field" htmlFor={`${ids}-task`}>
              {t("releaseRun.taskField")}
            </label>
            <textarea
              dir="auto"
              id={`${ids}-task`}
              className="input label-dialog__body release-steps__task"
              value={task}
              maxLength={4000}
              disabled={busy || !inApp}
              aria-describedby={`${ids}-task-hint`}
              onChange={(event) => {
                setTask(event.target.value);
              }}
              data-testid="release-session-task"
            />
            <p className="label-dialog__hint" id={`${ids}-task-hint`}>
              {t("releaseRun.taskHint")}
            </p>
          </>
        )}
        {error !== null && <ErrorBar message={error} testId="release-session-error" />}
        <p className="visually-hidden" role="status">
          {busy ? t("releaseRun.sessionStarting") : ""}
        </p>
        <div className="label-dialog__actions">
          <Button
            variant="secondary"
            busy={busy}
            onClick={onClose}
            data-testid="release-session-cancel"
          >
            {t("releaseRun.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            busy={busy}
            disabled={!inApp || choices === null || (mode === "agent" && agent === null)}
            data-testid="release-session-start"
          >
            {busy ? t("releaseRun.sessionStarting") : t("releaseRun.sessionStart")}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}
