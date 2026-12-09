// A change the orchestrator chat proposed (#340): the exact change (target, before and after)
// with OK and discard. Forge writes, answers to question cards, pausing or resuming a repo and
// stopping a worker all wait for the OK; the core applies a proposal at most once and reports the
// result, with a link where the forge has one. A new repository (#1654) shows the steps "New
// project" runs and its folder check; a folder that needs a decision is sent to that page.

import { useEffect, useRef } from "react";
import { openUrl } from "../../core/api";
import type { Proposal, ProposalSide, ProposalState, ProposalView } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { labelDiff, type ProposalCard, type ProposalFailure } from "./chat";
import { applyProposal, discardProposal, reloadProposal } from "./chatStore";
import { STATUS_TEXT } from "./GroupedList";
import { Button } from "../../ui/Button";
import { planLines, refusalKey, stepNameKey } from "../settings/setupFlow";
import { SetupSuggestions } from "../settings/SetupSuggestions";

const FAILURE_TEXT: Readonly<Record<ProposalFailure, MessageKey>> = {
  proposal_unknown: "dashboard.chatProposalUnknown",
  proposal_settled: "dashboard.chatProposalSettled",
  unknown: "dashboard.chatProposalActionFailed",
};

function kindText(proposal: Proposal): string {
  const { change } = proposal;
  switch (change.kind) {
    case "comment":
      return t("dashboard.chatProposalComment");
    case "labels":
      return t("dashboard.chatProposalLabels");
    case "status":
      return t("dashboard.chatProposalStatus", { status: t(STATUS_TEXT[change.status]) });
    case "close":
      return t("dashboard.chatProposalClose");
    case "reopen":
      return t("dashboard.chatProposalReopen");
    case "create_issue":
      return t("dashboard.chatProposalCreateIssue");
    case "answer":
      return t("dashboard.chatProposalAnswer");
    case "pause_repo":
      return t("dashboard.chatProposalPauseRepo");
    case "resume_repo":
      return t("dashboard.chatProposalResumeRepo");
    case "stop_worker":
      return t("dashboard.chatProposalStopWorker");
    case "create_repo":
      return t("dashboard.chatProposalCreateRepo");
  }
}

/**
 * Whether a new repository's OK has to wait: the folder was refused or holds secret-looking
 * files, which only the "New project" page lets the person confirm.
 */
export function createBlocked(view: ProposalView): boolean {
  const folder = view.setup?.folder ?? null;
  if (folder === null) return false;
  return folder.kind === "refused" || (folder.kind === "publish" && folder.secrets.length > 0);
}

/** The folder check as one line, the same words as on the "New project" page. */
function folderLine(view: ProposalView): string | null {
  const folder = view.setup?.folder ?? null;
  if (folder === null) return null;
  switch (folder.kind) {
    case "clone":
      return t("projectSetup.folderClone");
    case "refused":
      return t(refusalKey(folder.reason)) + (folder.detail === null ? "" : ` ${folder.detail}`);
    case "publish": {
      const what = folder.init
        ? "projectSetup.folderPublishPlain"
        : folder.commit
          ? "projectSetup.folderPublishNoCommit"
          : "projectSetup.folderPublishRepo";
      const text = t(what, { count: folder.files, branch: folder.branch ?? "" });
      return folder.secrets.length === 0
        ? text
        : `${text} ${t("projectSetup.folderSecrets")} ${folder.secrets.join(", ")}`;
    }
  }
}

/** A new repository: visibility, folder, activation and, while pending, the planned steps. */
function NewRepo({ view, base }: { readonly view: ProposalView; readonly base: string }) {
  const { change } = view.proposal;
  if (change.kind !== "create_repo") return null;
  const plan = view.setup?.plan ?? null;
  const checked = folderLine(view);
  const fills = view.setup?.folder?.kind === "publish";
  return (
    <>
      <dl className="chat-proposal__facts" data-testid={`${base}-repo`}>
        <dt>{t("dashboard.chatProposalVisibility")}</dt>
        <dd>{t(change.private ? "projectSetup.private" : "projectSetup.public")}</dd>
        <dt>{t("dashboard.chatProposalFolder")}</dt>
        <dd data-testid={`${base}-folder`}>
          {change.folder === null ? (
            t("dashboard.chatProposalNoFolder")
          ) : (
            <code>{change.folder}</code>
          )}
        </dd>
        <dt>{t("dashboard.chatProposalActivation")}</dt>
        <dd>
          {t(
            change.autopilot
              ? "dashboard.chatProposalActivateActive"
              : "dashboard.chatProposalActivatePaused",
          )}
        </dd>
      </dl>
      {checked !== null && view.state.phase === "pending" && (
        <p
          className={createBlocked(view) ? "chat-proposal__error" : "chat-proposal__note"}
          role={createBlocked(view) ? "alert" : undefined}
          data-testid={`${base}-folder-check`}
        >
          {checked}
        </p>
      )}
      {plan !== null && view.state.phase === "pending" && (
        <div className="chat-proposal__field">
          <span className="chat-proposal__field-label">{t("dashboard.chatProposalSteps")}</span>
          {plan.repo_exists && (
            <p className="chat-proposal__note" data-testid={`${base}-exists`}>
              {t("dashboard.chatProposalRepoExists")}
            </p>
          )}
          <ol className="chat-proposal__steps" data-testid={`${base}-steps`}>
            {planLines(plan, true, fills)
              .filter((line) => line.tone !== "skipped")
              .map((line) => (
                <li key={`${line.tone}-${line.kind}`}>{t(stepNameKey(line.kind))}</li>
              ))}
          </ol>
        </div>
      )}
      {createBlocked(view) && view.state.phase === "pending" && (
        <p className="chat-proposal__note" data-testid={`${base}-blocked`}>
          {t("dashboard.chatProposalCreateRepoBlocked")}
        </p>
      )}
      <SetupSuggestions suggestions={plan?.suggestions} />
    </>
  );
}

function target(proposal: Proposal): string {
  return proposal.number === null ? proposal.repo : `${proposal.repo} #${String(proposal.number)}`;
}

function phaseText(state: ProposalState): string {
  switch (state.phase) {
    case "pending":
      return t("dashboard.chatProposalPending");
    case "applying":
      return t("dashboard.chatProposalApplying");
    case "applied":
      return t("dashboard.chatProposalApplied");
    case "failed":
      return t("dashboard.chatProposalFailedState");
    case "discarded":
      return t("dashboard.chatProposalDiscarded");
  }
}

/** One side of the change: open or closed, and the labels with what changes marked. */
function SideRow({
  side,
  marked,
  mark,
  testId,
}: {
  readonly side: ProposalSide;
  readonly marked: readonly string[];
  readonly mark: "added" | "removed";
  readonly testId: string;
}) {
  return (
    <dd className="chat-proposal__side" data-testid={testId}>
      <span className={`chat-proposal__open chat-proposal__open--${side.open ? "open" : "closed"}`}>
        {t(side.open ? "dashboard.chatProposalOpen" : "dashboard.chatProposalClosed")}
      </span>
      {side.labels.length === 0 ? (
        <span className="chat-proposal__none">{t("dashboard.chatProposalNoLabels")}</span>
      ) : (
        <ul className="chat-proposal__labels">
          {side.labels.map((label) => {
            const changed = marked.includes(label);
            return (
              <li
                key={label}
                className={`chat-proposal__label${changed ? ` chat-proposal__label--${mark}` : ""}`}
              >
                {changed && (
                  <span className="visually-hidden">
                    {t(
                      mark === "added"
                        ? "dashboard.chatProposalLabelAdded"
                        : "dashboard.chatProposalLabelRemoved",
                    )}
                    :{" "}
                  </span>
                )}
                {changed && (
                  <span className="chat-proposal__label-mark" aria-hidden="true">
                    {mark === "added" ? "+" : "−"}
                  </span>
                )}
                {label}
              </li>
            );
          })}
        </ul>
      )}
    </dd>
  );
}

/** The text the change posts or creates: a comment, a close reason, a new issue, an answer. */
function Content({ view, base }: { readonly view: ProposalView; readonly base: string }) {
  const { change } = view.proposal;
  switch (change.kind) {
    case "answer": {
      const text = view.preview?.body ?? change.free_text;
      return text === null || text.trim() === "" ? null : (
        <div className="chat-proposal__text" data-testid={`${base}-body`}>
          {text}
        </div>
      );
    }
    case "comment":
      return (
        <div className="chat-proposal__text" data-testid={`${base}-body`}>
          {change.body}
        </div>
      );
    case "close":
      return change.reason === null || change.reason.trim() === "" ? null : (
        <div className="chat-proposal__field">
          <span className="chat-proposal__field-label">{t("dashboard.chatProposalReason")}</span>
          <div className="chat-proposal__text" data-testid={`${base}-body`}>
            {change.reason}
          </div>
        </div>
      );
    case "create_issue":
      return (
        <>
          <div className="chat-proposal__field">
            <span className="chat-proposal__field-label">
              {t("dashboard.chatProposalTitleField")}
            </span>
            <p className="chat-proposal__new-title" data-testid={`${base}-new-title`}>
              {change.title}
            </p>
          </div>
          {change.body.trim() !== "" && (
            <div className="chat-proposal__text" data-testid={`${base}-body`}>
              {change.body}
            </div>
          )}
        </>
      );
    case "create_repo":
      return <NewRepo view={view} base={base} />;
    default:
      return null;
  }
}

function Diff({ view, base }: { readonly view: ProposalView; readonly base: string }) {
  const { preview } = view;
  if (preview?.after == null) return null;
  const { added, removed } = labelDiff(preview.before, preview.after);
  return (
    <dl className="chat-proposal__diff" data-testid={`${base}-diff`}>
      {preview.before !== null && (
        <>
          <dt className="chat-proposal__side-label">{t("dashboard.chatProposalBefore")}</dt>
          <SideRow
            side={preview.before}
            marked={removed}
            mark="removed"
            testId={`${base}-before`}
          />
        </>
      )}
      <dt className="chat-proposal__side-label">{t("dashboard.chatProposalAfter")}</dt>
      <SideRow side={preview.after} marked={added} mark="added" testId={`${base}-after`} />
    </dl>
  );
}

function Outcome({
  view,
  busy,
  base,
}: {
  readonly view: ProposalView;
  readonly busy: boolean;
  readonly base: string;
}) {
  const { state } = view;
  switch (state.phase) {
    case "pending":
      return (
        <div className="chat-proposal__actions">
          <span className="chat-proposal__note">{t("dashboard.chatProposalNothingWritten")}</span>
          <Button
            variant="secondary"
            busy={busy}
            onClick={() => {
              discardProposal(view.id);
            }}
            data-testid={`${base}-discard`}
          >
            {t("dashboard.chatProposalDiscard")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            disabled={createBlocked(view)}
            onClick={() => {
              applyProposal(view.id);
            }}
            data-testid={`${base}-apply`}
          >
            {t("dashboard.chatProposalApply")}
          </Button>
        </div>
      );
    case "applied":
      // Pausing, resuming and stopping a worker change Gitoodo itself: nothing to open.
      return state.link === "" ? null : (
        <div className="chat-proposal__actions">
          <a
            className="chat-proposal__link"
            href={state.link}
            onClick={(event) => {
              event.preventDefault();
              openUrl(state.link).catch(() => undefined);
            }}
            data-testid={`${base}-link`}
          >
            {t("dashboard.chatProposalOpenLink")}
          </a>
        </div>
      );
    case "failed":
      return (
        <p className="chat-proposal__error" role="alert" data-testid={`${base}-error`}>
          <span className="chat-turn-error__mark" aria-hidden="true">
            !
          </span>
          <span>
            {t("dashboard.chatProposalFailed", { error: state.error })}
            {/* The forge's error ends without a full stop: the hint takes a line of its own. */}
            <br />
            {t("dashboard.chatProposalFailedHint")}
          </span>
        </p>
      );
    case "applying":
    case "discarded":
      return null;
  }
}

export function ChatProposal({
  entryKey,
  toolId,
  card,
}: {
  readonly entryKey: number;
  readonly toolId: string;
  readonly card: ProposalCard | undefined;
}) {
  const base = `chat-proposal-${String(entryKey)}`;
  const view = card?.view ?? null;
  const failure = card?.failure ?? null;
  const phase = view?.state.phase ?? null;
  const stateRef = useRef<HTMLSpanElement>(null);
  const sectionRef = useRef<HTMLElement>(null);
  const prevPhase = useRef(phase);
  // The decided card drops its buttons: focus moves to the result line instead of the page top.
  useEffect(() => {
    const was = prevPhase.current;
    prevPhase.current = phase;
    if (was !== "pending" || phase === "pending" || phase === null) return;
    const active = document.activeElement;
    if (
      active === null ||
      active === document.body ||
      sectionRef.current?.contains(active) === true
    ) {
      stateRef.current?.focus();
    }
  }, [phase]);

  if (view === null) {
    return (
      <div
        className="chat-proposal chat-proposal--quiet"
        aria-busy={failure === null}
        data-testid={base}
      >
        {failure === null ? (
          <span className="chat-proposal__note">{t("dashboard.chatProposalLoading")}</span>
        ) : (
          <div className="chat-proposal__actions">
            <span className="chat-proposal__note" data-testid={`${base}-error`}>
              {t(FAILURE_TEXT[failure])}
            </span>
            {failure === "unknown" && (
              <Button
                variant="secondary"
                busy={card?.busy === true}
                onClick={() => {
                  reloadProposal(toolId);
                }}
                data-testid={`${base}-retry`}
              >
                {t("dashboard.chatProposalRetry")}
              </Button>
            )}
          </div>
        )}
      </div>
    );
  }

  const { proposal, state } = view;
  const busy = card?.busy === true || state.phase === "applying";
  return (
    <section
      ref={sectionRef}
      className={`chat-proposal chat-proposal--${state.phase}`}
      aria-labelledby={`${base}-what`}
      aria-busy={busy}
      data-testid={base}
    >
      <header className="chat-proposal__head" data-testid={`${base}-head`}>
        <span className="chat-proposal__eyebrow">{t("dashboard.chatProposalTitle")}</span>
        <span
          ref={stateRef}
          tabIndex={-1}
          className={`chat-proposal__state chat-proposal__state--${state.phase}`}
          data-testid={`${base}-state`}
        >
          {phaseText(state)}
        </span>
      </header>
      <p className="chat-proposal__what" id={`${base}-what`}>
        <span className="chat-proposal__kind">{kindText(proposal)}</span>
        <span className="chat-proposal__target" data-testid={`${base}-target`}>
          {target(proposal)}
        </span>
      </p>
      {view.preview?.title != null && view.preview.title !== "" && (
        <p className="chat-proposal__item-title">{view.preview.title}</p>
      )}
      <Content view={view} base={base} />
      {state.phase === "pending" && <Diff view={view} base={base} />}
      {view.preview_error !== null && state.phase === "pending" && (
        <p className="chat-proposal__note" data-testid={`${base}-preview-error`}>
          {t("dashboard.chatProposalPreviewFailed", { error: view.preview_error })}
        </p>
      )}
      <Outcome view={view} busy={busy} base={base} />
      {failure !== null && (
        <p className="chat-proposal__note" role="alert" data-testid={`${base}-refused`}>
          {t(FAILURE_TEXT[failure])}
        </p>
      )}
    </section>
  );
}
