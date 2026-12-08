// The pieces of the memory page (#2075) that only show what they are given: an entry's row, a
// proposal's diff and an optimisation run. The page (MemoryPage.tsx) holds the state and sends
// the requests, and which inline question is open (delete a change's entries, a note for the next
// run); these components are rendered as they are in the tests.

import type {
  MemoryEntry,
  MemoryKind,
  MemoryScope,
  MemoryStatus,
  OptimizeAction,
  OptimizeChange,
  OptimizeCut,
  OptimizeCutState,
  OptimizeRun,
  OptimizeState,
} from "../../core/memoryApi";
import { Fragment, useState } from "react";
import { formatDateTime, t, tp, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Chip, type ChipTone } from "../../ui/Chip";
import { SelectBox } from "./BatchBar";
import {
  diffLines,
  MAX_NOTE_CHARS,
  needsPerson,
  removable,
  scopeLabel,
  undoable,
  waiting,
} from "./memoryModel";

export const PAGE = "settings-memory";

export const KIND_TEXT: Readonly<Record<MemoryKind, MessageKey>> = {
  fact: "memory.kindFact",
  procedure: "memory.kindProcedure",
  preference: "memory.kindPreference",
  location: "memory.kindLocation",
};

export const STATUS_TEXT: Readonly<Record<MemoryStatus, MessageKey>> = {
  active: "memory.statusActive",
  proposed: "memory.statusProposed",
  disputed: "memory.statusDisputed",
  archived: "memory.statusArchived",
};

const STATUS_TONE: Readonly<Record<MemoryStatus, ChipTone>> = {
  active: "neutral",
  proposed: "waiting",
  disputed: "waiting",
  archived: "stale",
};

const ORIGIN_TEXT: Readonly<Record<MemoryEntry["origin"], MessageKey>> = {
  human: "memory.originHuman",
  worker: "memory.originWorker",
  optimization: "memory.originOptimization",
};

const ACTION_TEXT: Readonly<Record<OptimizeAction, MessageKey>> = {
  merge: "memory.actionMerge",
  shorten: "memory.actionShorten",
  archive: "memory.actionArchive",
  conflict: "memory.actionConflict",
  rewrite: "memory.actionRewrite",
  keep: "memory.actionKeep",
};

const STATE_TEXT: Readonly<Record<OptimizeState, MessageKey>> = {
  applied: "memory.stateApplied",
  pending: "memory.statePending",
  rejected: "memory.stateRejected",
  undone: "memory.stateUndone",
  reported: "memory.stateReported",
  stale: "memory.stateStale",
  revisit: "memory.stateRevisit",
  removed: "memory.stateRemoved",
};

const STATE_TONE: Readonly<Record<OptimizeState, ChipTone>> = {
  applied: "selected",
  pending: "waiting",
  rejected: "stale",
  undone: "stale",
  reported: "outline",
  stale: "stale",
  revisit: "outline",
  removed: "stale",
};

const CUT_TEXT: Readonly<Record<OptimizeCutState, MessageKey>> = {
  proposed: "memory.cutProposed",
  applied: "memory.stateApplied",
  rejected: "memory.stateRejected",
  undone: "memory.stateUndone",
  stale: "memory.stateStale",
};

const CUT_TONE: Readonly<Record<OptimizeCutState, ChipTone>> = {
  proposed: "outline",
  applied: "selected",
  rejected: "stale",
  undone: "stale",
  stale: "stale",
};

function when(rfc3339: string): string {
  const ms = Date.parse(rfc3339);
  return Number.isNaN(ms) ? rfc3339 : formatDateTime(ms);
}

/** "≈ 12 tokens". */
export function tokensText(tokens: number): string {
  return tp("memory.tokens", tokens);
}

/** What a person can do with an entry in its status. */
export interface EntryActions {
  readonly onEdit: () => void;
  readonly onHistory: () => void;
  readonly onStatus: (status: MemoryStatus) => void;
  readonly onPin: (pinned: boolean) => void;
  /** Archives it (kept with its history, no longer given to workers); the page offers Undo. */
  readonly onRemove: () => void;
  readonly onAskDelete: () => void;
  readonly onCancelDelete: () => void;
  /** Deletes it for good; only in the archive view, after the confirmation. */
  readonly onDelete: () => void;
  readonly onToggle: () => void;
  /** Opens the note for the next optimisation run. */
  readonly onAskComment: () => void;
  readonly onCancelComment: () => void;
  /** Saves the note; an empty text withdraws it. */
  readonly onReview: (text: string) => void;
}

/**
 * A person's note for the next optimisation run, inline under what it is about: the run must
 * answer it with a new proposal (rewrite, archive, or keep with a reason).
 */
function NoteForm({
  initial,
  busy,
  testId,
  onSave,
  onCancel,
}: {
  readonly initial: string;
  readonly busy: boolean;
  readonly testId: string;
  readonly onSave: (text: string) => void;
  readonly onCancel: () => void;
}) {
  const [text, setText] = useState(initial);
  const chars = Array.from(text.trim()).length;
  const over = chars > MAX_NOTE_CHARS;
  return (
    <div className="memory-note-form" data-testid={testId}>
      <label className="memory-note-form__label" htmlFor={`${testId}-text`}>
        {t("memory.commentTitle")}
      </label>
      <p className="memory-note-form__hint" id={`${testId}-hint`}>
        {t("memory.commentHint")}
      </p>
      <textarea
        id={`${testId}-text`}
        className="input memory-note-form__text"
        value={text}
        rows={3}
        maxLength={MAX_NOTE_CHARS + 100}
        disabled={busy}
        autoFocus
        onChange={(event) => {
          setText(event.target.value);
        }}
        aria-describedby={`${testId}-hint ${testId}-count`}
        data-testid={`${testId}-text`}
      />
      <p
        className={`memory-dialog__count${over ? " memory-dialog__count--over" : ""}`}
        id={`${testId}-count`}
      >
        {t("memory.commentCount", { chars, max: MAX_NOTE_CHARS })}
      </p>
      <div className="memory-entry__actions">
        <Button
          variant="primary"
          busy={busy}
          disabled={chars === 0 || over}
          onClick={() => {
            onSave(text);
          }}
          data-testid={`${testId}-save`}
        >
          {t("memory.commentSave")}
        </Button>
        <Button variant="secondary" onClick={onCancel} data-testid={`${testId}-cancel`}>
          {t("memory.cancel")}
        </Button>
      </div>
    </div>
  );
}

/** "Your note: …" on an entry or a change, with Withdraw where it still waits for a run. */
function ReviewNote({
  note,
  testId,
  busy,
  onWithdraw,
}: {
  readonly note: string;
  readonly testId: string;
  readonly busy: boolean;
  readonly onWithdraw?: () => void;
}) {
  return (
    <div className="memory-review" data-testid={testId}>
      <p className="memory-entry__note">{t("memory.yourNote", { note })}</p>
      {onWithdraw !== undefined && (
        <button
          type="button"
          className="memory-waiting__link"
          disabled={busy}
          onClick={onWithdraw}
          data-testid={`${testId}-withdraw`}
        >
          {t("memory.noteWithdraw")}
        </button>
      )}
    </div>
  );
}

export function EntryRow({
  entry,
  repos,
  busy,
  confirming,
  commenting = false,
  selected,
  archiveView,
  actions,
}: {
  readonly entry: MemoryEntry;
  readonly repos: readonly MemoryScope[];
  readonly busy: boolean;
  /** Asks before deleting it for good. */
  readonly confirming: boolean;
  /** The note for the next optimisation run is open. */
  readonly commenting?: boolean;
  readonly selected: boolean;
  /** The filter shows the archive only: the one place that deletes for good. */
  readonly archiveView: boolean;
  readonly actions: EntryActions;
}) {
  const testId = `${PAGE}-entry-${String(entry.id)}`;
  const label = t("memory.entryLabel", { id: String(entry.id) });
  const inUse = entry.status === "active" || entry.status === "proposed";
  const review = entry.review ?? null;
  return (
    <li
      className={`memory-entry${needsPerson(entry) ? " memory-entry--waiting" : ""}`}
      data-testid={testId}
      data-status={entry.status}
    >
      <div className="memory-entry__head">
        <SelectBox
          id={entry.id}
          checked={selected}
          disabled={busy}
          onToggle={actions.onToggle}
          testId={`${testId}-select`}
        />
        <span className="memory-entry__id">#{entry.id}</span>
        <Chip tone="outline">{t(KIND_TEXT[entry.kind])}</Chip>
        <Chip tone="neutral" className="memory-entry__scope" title={scopeLabel(entry.scope, repos)}>
          {scopeLabel(entry.scope, repos)}
        </Chip>
        {entry.status !== "active" && (
          <Chip tone={STATUS_TONE[entry.status]} data-testid={`${testId}-status`}>
            {t(STATUS_TEXT[entry.status])}
          </Chip>
        )}
        {entry.pinned && (
          <Chip tone="selected" data-testid={`${testId}-pinned`}>
            {t("memory.pinned")}
          </Chip>
        )}
        <span className="memory-entry__tokens" data-testid={`${testId}-tokens`}>
          {tokensText(entry.tokens)}
        </span>
      </div>
      <p className="memory-entry__text">{entry.text}</p>
      <p className="memory-entry__meta">
        {[
          t(ORIGIN_TEXT[entry.origin]),
          entry.use_count > 0 ? tp("memory.used", entry.use_count) : t("memory.neverUsed"),
          entry.last_used === null ? null : t("memory.lastUsed", { when: when(entry.last_used) }),
          entry.status === "proposed" && entry.seen_in > 1
            ? tp("memory.seenIn", entry.seen_in)
            : null,
        ]
          .filter((part) => part !== null)
          .join(" · ")}
      </p>
      {entry.status === "disputed" && entry.note !== null && (
        <p className="memory-entry__note" data-testid={`${testId}-note`}>
          {t("memory.disputedBecause", { note: entry.note })}
        </p>
      )}
      {review !== null && !commenting && (
        <ReviewNote
          note={review}
          busy={busy}
          testId={`${testId}-review`}
          onWithdraw={() => {
            actions.onReview("");
          }}
        />
      )}
      {commenting ? (
        <NoteForm
          initial={review ?? ""}
          busy={busy}
          testId={`${testId}-comment-form`}
          onSave={actions.onReview}
          onCancel={actions.onCancelComment}
        />
      ) : confirming ? (
        <div className="memory-entry__actions" role="group" aria-label={label}>
          <p className="memory-entry__confirm">
            {t("memory.deleteAsk", { entries: tp("memory.entries", 1) })}
          </p>
          <Button
            variant="secondary"
            busy={busy}
            onClick={actions.onCancelDelete}
            autoFocus
            data-testid={`${testId}-keep`}
          >
            {t("memory.deleteKeep")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={actions.onDelete}
            data-testid={`${testId}-delete-confirm`}
          >
            {t("memory.deleteForGood")}
          </Button>
        </div>
      ) : (
        <div className="memory-entry__actions" role="group" aria-label={label}>
          {entry.status === "proposed" && (
            <>
              <Button
                variant="primary"
                busy={busy}
                onClick={() => {
                  actions.onStatus("active");
                }}
                data-testid={`${testId}-approve`}
              >
                {t("memory.approve")}
              </Button>
            </>
          )}
          {entry.status === "disputed" && (
            <>
              <Button
                variant="primary"
                busy={busy}
                onClick={() => {
                  actions.onStatus("active");
                }}
                data-testid={`${testId}-keep-using`}
              >
                {t("memory.keepUsing")}
              </Button>
            </>
          )}
          <Button
            variant="secondary"
            busy={busy}
            aria-label={t("memory.editLabel", { id: String(entry.id) })}
            onClick={actions.onEdit}
            data-testid={`${testId}-edit`}
          >
            {t("memory.edit")}
          </Button>
          {entry.status === "active" && (
            <>
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  actions.onPin(!entry.pinned);
                }}
                data-testid={`${testId}-pin`}
              >
                {t(entry.pinned ? "memory.unpin" : "memory.pin")}
              </Button>
            </>
          )}
          {inUse && (
            <Button
              variant="secondary"
              busy={busy}
              aria-label={t("memory.commentEntryLabel", { id: String(entry.id) })}
              onClick={actions.onAskComment}
              data-testid={`${testId}-comment`}
            >
              {t("memory.comment")}
            </Button>
          )}
          {entry.status === "archived" && (
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                actions.onStatus("active");
              }}
              data-testid={`${testId}-restore`}
            >
              {t("memory.restore")}
            </Button>
          )}
          <Button
            variant="secondary"
            busy={busy}
            aria-label={t("memory.historyLabel", { id: String(entry.id) })}
            onClick={actions.onHistory}
            data-testid={`${testId}-history`}
          >
            {t("memory.history")}
          </Button>
          {entry.status !== "archived" && (
            <Button
              variant="secondary"
              busy={busy}
              aria-label={t("memory.removeLabel", { id: String(entry.id) })}
              onClick={actions.onRemove}
              data-testid={`${testId}-remove`}
            >
              {t("memory.remove")}
            </Button>
          )}
          {entry.status === "archived" && archiveView && (
            <Button
              variant="secondary"
              busy={busy}
              aria-label={t("memory.deleteLabel", { id: String(entry.id) })}
              onClick={actions.onAskDelete}
              data-testid={`${testId}-delete`}
            >
              {t("memory.deleteForGood")}
            </Button>
          )}
        </div>
      )}
    </li>
  );
}

/** A line diff: removed lines struck through, added ones marked; each line named for readers. */
export function DiffView({ diff, testId }: { readonly diff: string; readonly testId: string }) {
  const lines = diffLines(diff);
  if (lines.length === 0) return null;
  return (
    <div className="memory-diff" data-testid={testId}>
      {lines.map((line) => (
        <p key={line.at} className={`memory-diff__line memory-diff__line--${line.kind}`}>
          <span className="memory-diff__mark" aria-hidden="true">
            {line.kind === "removed" ? "−" : line.kind === "added" ? "+" : " "}
          </span>
          {line.kind !== "same" && (
            <span className="visually-hidden">
              {t(line.kind === "removed" ? "memory.diffRemoved" : "memory.diffAdded")}
            </span>
          )}
          {line.kind === "removed" ? (
            <del>{line.text}</del>
          ) : line.kind === "added" ? (
            <ins>{line.text}</ins>
          ) : (
            line.text
          )}
        </p>
      ))}
    </div>
  );
}

/** "Saves 12 tokens" or "Costs 3 tokens". */
function savingText(before: number, after: number): string {
  const saved = before - after;
  return saved >= 0 ? tp("memory.saves", saved) : tp("memory.costs", -saved);
}

export interface RunActions {
  readonly onApprove: (change?: number) => void;
  readonly onReject: (change?: number) => void;
  /** Undoes applied changes, or one removal of a change's entries. */
  readonly onUndo: (change?: number) => void;
  readonly onRejectCut: (cut: number) => void;
  /** Uses the shorter rule text in this installation's worker briefs. */
  readonly onApproveCut: (cut: number) => void;
  readonly onUndoCut: (cut: number) => void;
  /** Opens the inline confirmation for deleting the change's entries. */
  readonly onAskDelete: (change: number) => void;
  readonly onAskComment: (change: number) => void;
  readonly onCancelAsk: () => void;
  /** Archives the change's entries (history kept); the page offers Undo. */
  readonly onRemoveEntries: (change: number) => void;
  /** A note on the change's entries for the next run; the waiting change is set aside. */
  readonly onReview: (ids: readonly number[], text: string) => void;
}

/** The inline question open on a run's change: delete its entries, or a note on them. */
export type ChangeAsk = { readonly change: number; readonly kind: "delete" | "comment" } | null;

function ChangeItem({
  run,
  change,
  busy,
  asking,
  actions,
}: {
  readonly run: number;
  readonly change: OptimizeChange;
  readonly busy: boolean;
  readonly asking: "delete" | "comment" | null;
  readonly actions: RunActions;
}) {
  const testId = `${PAGE}-run-${String(run)}-change-${String(change.index)}`;
  const ids = change.entries.map((e) => `#${String(e.id)}`).join(", ");
  const entryIds = change.entries.map((e) => e.id);
  const several = change.entries.length > 1;
  // A pinned entry or one a person wrote; an answer to a note waits for a person too, but is
  // marked by the note itself.
  const guarded = change.entries.some((e) => e.pinned || e.human);
  const textsOnly = change.action === "conflict" || change.action === "keep";
  // Deleting or a note answers it in place of the proposal; a contradiction takes a note too.
  const canRemove = removable(change);
  const canComment = canRemove || (change.action === "conflict" && change.state === "reported");
  return (
    <li className="memory-change" data-testid={testId} data-state={change.state}>
      <div className="memory-change__head">
        <span className="memory-change__title">{t(ACTION_TEXT[change.action], { ids })}</span>
        <Chip tone={STATE_TONE[change.state]} data-testid={`${testId}-state`}>
          {t(STATE_TEXT[change.state])}
        </Chip>
        {guarded && change.state === "pending" && (
          <Chip tone="outline">{t("memory.protected")}</Chip>
        )}
        {!textsOnly && (
          <span className="memory-entry__tokens">
            {savingText(change.tokens_before, change.tokens_after)}
          </span>
        )}
      </div>
      {change.review !== undefined && (
        <ReviewNote note={change.review} busy={busy} testId={`${testId}-review`} />
      )}
      <p className="memory-change__reason">{change.reason}</p>
      {textsOnly ? (
        <ul className="memory-change__texts">
          {change.entries.map((e) => (
            <li key={e.id}>
              <span className="memory-entry__id">#{e.id}</span> {e.text}
            </li>
          ))}
        </ul>
      ) : (
        <DiffView diff={change.diff} testId={`${testId}-diff`} />
      )}
      {asking === "comment" ? (
        <NoteForm
          // Set aside by a note, the person refines it; an answer to one takes a new note.
          initial={change.state === "revisit" ? (change.review ?? "") : ""}
          busy={busy}
          testId={`${testId}-comment-form`}
          onSave={(text) => {
            actions.onReview(entryIds, text);
          }}
          onCancel={actions.onCancelAsk}
        />
      ) : asking === "delete" ? (
        <div
          className="memory-entry__actions"
          role="group"
          aria-label={t(ACTION_TEXT[change.action], { ids })}
        >
          <p className="memory-entry__confirm">
            {t("memory.deleteEntriesAsk", { entries: tp("memory.entries", entryIds.length) })}
          </p>
          <Button
            variant="secondary"
            busy={busy}
            onClick={actions.onCancelAsk}
            autoFocus
            data-testid={`${testId}-keep`}
          >
            {t("memory.deleteKeep")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              actions.onRemoveEntries(change.index);
            }}
            data-testid={`${testId}-delete-confirm`}
          >
            {t("memory.deleteEntriesConfirm")}
          </Button>
        </div>
      ) : (
        (change.state === "pending" ||
          change.state === "applied" ||
          change.state === "removed" ||
          canRemove ||
          canComment) && (
          <div className="memory-entry__actions">
            {change.state === "pending" && (
              <>
                <Button
                  variant="primary"
                  busy={busy}
                  onClick={() => {
                    actions.onApprove(change.index);
                  }}
                  data-testid={`${testId}-approve`}
                >
                  {t("memory.take")}
                </Button>
                <Button
                  variant="secondary"
                  busy={busy}
                  onClick={() => {
                    actions.onReject(change.index);
                  }}
                  data-testid={`${testId}-reject`}
                >
                  {t("memory.discard")}
                </Button>
              </>
            )}
            {(change.state === "applied" || change.state === "removed") && (
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  actions.onUndo(change.index);
                }}
                data-testid={`${testId}-undo`}
              >
                {t("memory.undo")}
              </Button>
            )}
            {canComment && (
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  actions.onAskComment(change.index);
                }}
                data-testid={`${testId}-comment`}
              >
                {t("memory.comment")}
              </Button>
            )}
            {canRemove && (
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  actions.onAskDelete(change.index);
                }}
                data-testid={`${testId}-delete`}
              >
                {t(several ? "memory.deleteEntries" : "memory.deleteEntry")}
              </Button>
            )}
          </div>
        )
      )}
    </li>
  );
}

function CutItem({
  run,
  cut,
  busy,
  actions,
}: {
  readonly run: number;
  readonly cut: OptimizeCut;
  readonly busy: boolean;
  readonly actions: RunActions;
}) {
  const testId = `${PAGE}-run-${String(run)}-cut-${String(cut.index)}`;
  const open = cut.state === "proposed" || cut.state === "undone";
  return (
    <li className="memory-change" data-testid={testId} data-state={cut.state}>
      <div className="memory-change__head">
        <span className="memory-change__title">{t("memory.cutTitle", { rule: cut.rule })}</span>
        <Chip tone={CUT_TONE[cut.state]} data-testid={`${testId}-state`}>
          {t(CUT_TEXT[cut.state])}
        </Chip>
        <span className="memory-entry__tokens">
          {savingText(cut.tokens_before, cut.tokens_after)}
        </span>
      </div>
      <p className="memory-change__reason">{cut.reason}</p>
      {cut.note !== undefined && (
        <p className="memory-entry__note" data-testid={`${testId}-note`}>
          {cut.note}
        </p>
      )}
      <DiffView diff={cut.diff} testId={`${testId}-diff`} />
      {(open || cut.state === "applied") && (
        <div className="memory-entry__actions">
          {open && (
            <>
              <Button
                variant="primary"
                busy={busy}
                onClick={() => {
                  actions.onApproveCut(cut.index);
                }}
                data-testid={`${testId}-approve`}
              >
                {t("memory.take")}
              </Button>
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  actions.onRejectCut(cut.index);
                }}
                data-testid={`${testId}-reject`}
              >
                {t("memory.discard")}
              </Button>
            </>
          )}
          {cut.state === "applied" && (
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                actions.onUndoCut(cut.index);
              }}
              data-testid={`${testId}-undo`}
            >
              {t("memory.undo")}
            </Button>
          )}
        </div>
      )}
    </li>
  );
}

/** One optimisation run: what it saved, what waits, every change with its diff. */
export function RunCard({
  run,
  busy,
  open,
  asking = null,
  actions,
}: {
  readonly run: OptimizeRun;
  readonly busy: boolean;
  /** The newest run, and any run with something waiting, starts open. */
  readonly open: boolean;
  /** The inline question open on one of its changes. */
  readonly asking?: ChangeAsk;
  readonly actions: RunActions;
}) {
  const testId = `${PAGE}-run-${String(run.id)}`;
  const open_ = waiting(run);
  const applied = undoable(run);
  const pendingChanges = run.changes.filter((c) => c.state === "pending").length;
  const summary = [
    tp("memory.runSaved", run.savings.applied),
    open_ > 0 ? tp("memory.runWaiting", open_) : null,
  ]
    .filter((part) => part !== null)
    .join(" · ");
  return (
    <details className="memory-run" open={open} data-testid={testId}>
      <summary className="memory-run__summary" data-testid={`${testId}-summary`}>
        <span className="memory-run__title">{t("memory.runTitle", { when: when(run.at) })}</span>
        <span className="memory-run__meta">{summary}</span>
      </summary>
      {run.changes.length === 0 && run.cuts.length === 0 ? (
        <p className="memory-run__empty">{t("memory.runEmpty")}</p>
      ) : (
        <>
          {(open_ > 1 || applied > 1) && (
            <div className="memory-entry__actions memory-run__all">
              {pendingChanges > 1 && (
                <Button
                  variant="primary"
                  busy={busy}
                  onClick={() => {
                    actions.onApprove();
                  }}
                  data-testid={`${testId}-approve-all`}
                >
                  {t("memory.takeAll")}
                </Button>
              )}
              {open_ > 1 && (
                <Button
                  variant="secondary"
                  busy={busy}
                  onClick={() => {
                    actions.onReject();
                  }}
                  data-testid={`${testId}-reject-all`}
                >
                  {t("memory.discardAll")}
                </Button>
              )}
              {applied > 1 && (
                <Button
                  variant="secondary"
                  busy={busy}
                  onClick={() => {
                    actions.onUndo();
                  }}
                  data-testid={`${testId}-undo-all`}
                >
                  {t("memory.undoAll")}
                </Button>
              )}
            </div>
          )}
          <ul className="memory-run__changes">
            {/* What waits for a person comes first, then what is done (#2241 follow-up). */}
            {[true, false].map((waits) => (
              <Fragment key={waits ? "waiting" : "done"}>
                {run.changes
                  .filter((c) => (c.state === "pending") === waits)
                  .map((change) => (
                    <ChangeItem
                      key={change.index}
                      run={run.id}
                      change={change}
                      busy={busy}
                      asking={asking?.change === change.index ? asking.kind : null}
                      actions={actions}
                    />
                  ))}
                {run.cuts
                  .filter((c) => (c.state === "proposed") === waits)
                  .map((cut) => (
                    <CutItem
                      key={`cut-${String(cut.index)}`}
                      run={run.id}
                      cut={cut}
                      busy={busy}
                      actions={actions}
                    />
                  ))}
              </Fragment>
            ))}
          </ul>
          {run.cuts.length > 0 && <p className="memory-run__note">{t("memory.cutsNote")}</p>}
        </>
      )}
      {run.skipped.length > 0 && (
        <p className="memory-run__note">{tp("memory.runSkipped", run.skipped.length)}</p>
      )}
    </details>
  );
}
