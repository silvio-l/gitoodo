// An issue or pull request of the repo page, inside the app (#492): description, labels, people,
// linked pulls and checks, the whole thread with question cards and answers, and the write
// actions (comment, close or reopen, labels). Everything is read and written by the core with
// the account the repo is connected with; a comment shows only once the forge has confirmed it.

import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  closeIssue,
  issueThread,
  openUrl,
  postComment,
  reopenIssue,
  type IssueTarget,
} from "../../core/api";
import { replyTarget, type ReplyTarget } from "../../core/replyApi";
import type { ChecksState, IssueThread, PlannedRelease } from "../../core/types";
import { formatAge, t, type MessageKey } from "../../i18n";
import type { QuestionBlock } from "../../question/types";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { ErrorBar } from "../../ui/ErrorBar";
import { useFocusRescue } from "../../ui/focusRescue";
import { Icon } from "../../ui/Icon";
import { backdropClick, showModalWithOpener } from "../../ui/modalDialog";
import { MarkdownEditor } from "../../ui/MarkdownEditor";
import { LabelDialog } from "../dashboard/LabelDialog";
import { CLOSE_ERROR_KEYS, errorText } from "../detail/errors";
import { loadErrorText } from "./loadError";
import { Markdown } from "../detail/MarkdownText";
import { answerChips, chipWord } from "../detail/model";
import { canSend, threadEntries, type ItemLink } from "./itemThread";
import type { RepoItem } from "./repoItems";
import { priorityOf, type PriorityNames } from "../../core/priority";
import { priorityKey, usePendingLabels } from "../../state/priority";
import { PriorityActions, priorityStepOf, takePriorityStep } from "./PriorityActions";
import "../dashboard/BoardSheet.css";
import "../detail/DetailView.css";
import "./RepoItemSheet.css";
import { InlineText } from "../../ui/InlineText";
import { ReplyDialog } from "./ReplyDialog";
import { PullCare } from "./PullCare";

const MAC = typeof navigator !== "undefined" && navigator.userAgent.includes("Mac");

const CHECKS_TEXT: Readonly<Record<ChecksState, MessageKey>> = {
  success: "dashboard.checksSuccess",
  failure: "dashboard.checksFailure",
  pending: "dashboard.checksPending",
  none: "dashboard.checksNone",
};

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly error: unknown }
  | { readonly state: "ready"; readonly thread: IssueThread };

/** A question block of the format as a card: each question with its options. */
function QuestionCard({
  block,
  open,
  testId,
}: {
  readonly block: QuestionBlock;
  readonly open: boolean;
  readonly testId: string;
}) {
  return (
    <div className="item-sheet__card item-sheet__card--question" data-testid={testId}>
      <p className="item-sheet__card-head">
        {t("repoItems.questionCard")}
        <span className={`item-sheet__badge${open ? " item-sheet__badge--open" : ""}`}>
          {t(open ? "repoItems.questionOpen" : "repoItems.questionAnswered")}
        </span>
      </p>
      <ol className="item-sheet__questions">
        {block.questions.map((q) => (
          <li key={q.number} value={q.number}>
            <bdi>
              <InlineText text={q.text} />
            </bdi>
            {(q.kind === "single" || q.kind === "multiple") && (
              <ul className="item-sheet__options">
                {q.options.map((o) => (
                  <li key={o.key}>
                    <span className="item-sheet__key">{o.key})</span>{" "}
                    <bdi>
                      <InlineText text={o.label} />
                    </bdi>
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}

// Unsent comment drafts per item; kept while the app runs (#1313).
const COMMENT_DRAFTS = new Map<string, string>();

export function RepoItemSheet({
  item,
  links,
  accountLabel,
  questionWaiting,
  status = "",
  now,
  onAnswer,
  onClose,
  priorityNames = null,
  releases = null,
}: {
  readonly item: RepoItem;
  readonly now: number;
  readonly links: readonly ItemLink[];
  /** The account the repo is connected with; comments go out as it. */
  readonly accountLabel: string;
  /** The item's question is in the question queue; "Answer" opens it there. */
  readonly questionWaiting: boolean;
  /**
   * Where the item stands with the autopilot (`itemStanding`): just created, its place in the
   * queue, or that the paused autopilot will not start it. Empty: nothing to say.
   */
  readonly status?: string;
  readonly onAnswer: () => void;
  readonly onClose: () => void;
  /** The repo's priority labels where the orchestrator works: an open issue gets the steps. */
  readonly priorityNames?: PriorityNames | null;
  /** The repo's open releases, for what a reply to an external reporter says (#1853). */
  readonly releases?: readonly PlannedRelease[] | null;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  const uid = useId();

  const target: IssueTarget = useMemo(
    () => ({ account: item.account, repo: item.repo, number: item.number, kind: item.kind }),
    [item.account, item.repo, item.number, item.kind],
  );

  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    issueThread(target).then(
      (thread) => {
        if (live) setLoad({ state: "ready", thread });
      },
      (error: unknown) => {
        if (live) setLoad({ state: "failed", error });
      },
    );
    return () => {
      live = false;
    };
  }, [target, attempt]);
  const reload = useCallback(() => {
    setLoad({ state: "loading" });
    setAttempt((a) => a + 1);
  }, []);

  const thread = load.state === "ready" ? load.thread : null;
  const entries = useMemo(() => threadEntries(thread?.comments ?? []), [thread]);
  const bodyQuestions = useMemo(
    () => threadEntries(thread === null ? [] : [{ ...COMMENT_STUB, body: thread.issue.body }]),
    [thread],
  );
  // A body question counts as answered once any comment answers it.
  const answeredIds = useMemo(
    () => new Set(entries.flatMap((e) => (e.answer === undefined ? [] : [e.answer.blockId]))),
    [entries],
  );
  const isOpen = thread?.issue.open ?? item.bucket !== "closed";
  const forgeUrl = item.url === "" ? (thread?.issue.html_url ?? "") : item.url;
  const labels = usePendingLabels(
    priorityKey(item.account, item.repo, item.number),
    thread?.issue.labels ?? item.labels,
    priorityNames ?? [],
    now,
  );
  const prioritized = priorityNames !== null && item.kind === "issue" && isOpen;
  // The thread was read once; a confirmed step updates its labels.
  const stepped = (confirmed: readonly string[]) => {
    setLoad((l) =>
      l.state === "ready"
        ? { ...l, thread: { ...l.thread, issue: { ...l.thread.issue, labels: [...confirmed] } } }
        : l,
    );
  };
  const assignees = thread?.issue.assignees ?? item.assignees;

  // Live notes ("Comment posted.") for screen readers and as quiet confirmation.
  const [note, setNote] = useState("");

  // --- Comment composer: the comment joins the thread only once the forge returned it.
  // The unsent text outlives the sheet (Escape, switching items) for the rest of the session (#1313).
  const draftKey = priorityKey(item.account, item.repo, item.number);
  const [draftState, setDraftState] = useState(() => COMMENT_DRAFTS.get(draftKey) ?? "");
  const draft = draftState;
  const setDraft = useCallback(
    (value: string) => {
      if (value === "") COMMENT_DRAFTS.delete(draftKey);
      else COMMENT_DRAFTS.set(draftKey, value);
      setDraftState(value);
    },
    [draftKey],
  );
  const [preview, setPreview] = useState(false);
  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<unknown>(null);
  // Buttons disabled while the forge works drop the focus to the page (#1158): once done, the
  // comment field or the close/reopen button takes it again.
  const rescueToField = useFocusRescue(
    sending,
    () => document.getElementById(`${uid}-draft-editor`) ?? document.getElementById(`${uid}-draft`),
  );
  const send = useCallback(() => {
    if (!canSend(draft, sending)) return;
    setSending(true);
    setSendError(null);
    postComment(target, draft).then(
      (comment) => {
        setLoad((l) =>
          l.state === "ready"
            ? { ...l, thread: { ...l.thread, comments: [...l.thread.comments, comment] } }
            : l,
        );
        rescueToField();
        setDraft("");
        setPreview(false);
        setSending(false);
        setNote(t("repoItems.posted"));
      },
      (error: unknown) => {
        rescueToField();
        setSending(false);
        setSendError(error);
      },
    );
  }, [draft, sending, target, rescueToField, setDraft]);

  // --- Close and reopen.
  const [acting, setActing] = useState(false);
  const [actError, setActError] = useState<unknown>(null);
  const toggleButton = useRef<HTMLButtonElement>(null);
  const rescueToToggle = useFocusRescue(acting, () => toggleButton.current);
  const toggleOpen = () => {
    if (acting) return;
    setActing(true);
    setActError(null);
    const closing = isOpen;
    (closing ? closeIssue(target, null).then(() => undefined) : reopenIssue(target)).then(
      () => {
        rescueToToggle();
        setActing(false);
        setNote(t(closing ? "repoItems.closedDone" : "repoItems.reopenedDone"));
        setLoad((l) =>
          l.state === "ready"
            ? { ...l, thread: { ...l.thread, issue: { ...l.thread.issue, open: !closing } } }
            : l,
        );
      },
      (error: unknown) => {
        rescueToToggle();
        setActing(false);
        setActError(error);
      },
    );
  };

  const [labelsOpen, setLabelsOpen] = useState(false);

  // --- Reply to an external reporter (#1853): offered once the read issue names an origin.
  const [reply, setReply] = useState<ReplyTarget | null>(null);
  const [replyOpen, setReplyOpen] = useState(false);
  useEffect(() => {
    if (thread === null || item.kind !== "issue") return;
    let live = true;
    replyTarget({
      account: item.account,
      repo: item.repo,
      url: thread.issue.html_url,
      body: thread.issue.body,
      author: thread.issue.author,
      number: item.number,
      title: thread.issue.title,
      open: thread.issue.open,
    }).then(
      (found) => {
        if (live) setReply(found);
      },
      () => {
        if (live) setReply(null);
      },
    );
    return () => {
      live = false;
    };
  }, [thread, item.kind, item.account, item.repo, item.number]);
  const nested = labelsOpen || replyOpen;

  const ref = `${item.repo} #${String(item.number)}`;
  const kindText = t(item.kind === "pull" ? "repoItems.kindPull" : "repoItems.kindIssue");
  const titleId = `${uid}-title`;
  const draftId = `${uid}-draft`;
  const hintId = `${uid}-hint`;

  return (
    <dialog
      ref={dialog}
      className="board-sheet item-sheet"
      aria-labelledby={titleId}
      data-testid="repo-item-sheet"
      onCancel={(event) => {
        event.preventDefault();
        if (!nested) onClose();
      }}
      onKeyDown={(event) => {
        if (!prioritized || nested) return;
        const step = priorityStepOf(event);
        if (step === null) return;
        event.preventDefault();
        takePriorityStep(target, labels, step, priorityNames, stepped);
      }}
      onClick={(event) => {
        const hit = backdropClick(event);
        if (hit === null) return;
        onClose();
        // A sidebar line under the pointer opens in the same click.
        hit.through?.click();
      }}
    >
      <div className="board-sheet__body">
        <header className="board-sheet__head" data-testid="repo-item-sheet-head">
          <div className="board-sheet__titles">
            <p className="board-sheet__ref">
              {ref} · {kindText} ·{" "}
              <span
                className={`item-sheet__state item-sheet__state--${isOpen ? "open" : "closed"}`}
                data-testid="repo-item-sheet-state"
              >
                {t(isOpen ? "repoItems.stateOpen" : "repoItems.stateClosed")}
              </span>
            </p>
            <h2 className="board-sheet__title" id={titleId}>
              <bdi>{thread?.issue.title ?? item.title}</bdi>
            </h2>
          </div>
          <button
            type="button"
            className="item-sheet__icon-button"
            aria-label={t("repoItems.sheetDismiss")}
            title={t("repoItems.sheetDismiss")}
            onClick={onClose}
            data-testid="repo-item-sheet-close"
          >
            <Icon name="close" />
          </button>
        </header>
        <p className="item-sheet__standing" role="status" data-testid="repo-item-sheet-standing">
          {status}
        </p>

        <dl className="board-sheet__facts">
          {thread !== null && thread.issue.author !== "" && (
            <div className="board-sheet__fact">
              <dt>{t("repoItems.author")}</dt>
              <dd>
                <bdi>{thread.issue.author}</bdi>
              </dd>
            </div>
          )}
          <div className="board-sheet__fact">
            <dt>{t("repoItems.labels")}</dt>
            <dd data-testid="repo-item-sheet-labels">
              {labels.length === 0 ? (
                <span className="board-sheet__none">{t("repoItems.noLabels")}</span>
              ) : (
                <span className="board-sheet__chips">
                  {labels.map((label) => (
                    <Chip key={label} tone="outline">
                      {label}
                    </Chip>
                  ))}
                </span>
              )}
            </dd>
          </div>
          {prioritized && (
            <div className="board-sheet__fact">
              <dt>{t("repoItems.priority")}</dt>
              <dd className="item-sheet__priority" data-testid="repo-item-sheet-priority">
                <span>{priorityNames[priorityOf(labels, priorityNames)]}</span>
                <PriorityActions
                  target={target}
                  labels={labels}
                  names={priorityNames}
                  testId="repo-item-sheet-priority-step"
                  always
                  onDone={stepped}
                />
              </dd>
            </div>
          )}
          <div className="board-sheet__fact">
            <dt>{t("repoItems.assignees")}</dt>
            <dd>
              {assignees.length === 0 ? (
                <span className="board-sheet__none">{t("repoItems.nobody")}</span>
              ) : (
                <bdi>{assignees.join(", ")}</bdi>
              )}
            </dd>
          </div>
          {links.length > 0 && (
            <div className="board-sheet__fact">
              <dt>
                {t(item.kind === "issue" ? "repoItems.linkedPulls" : "repoItems.linkedIssues")}
              </dt>
              <dd>
                <ul className="item-sheet__links" data-testid="repo-item-sheet-links">
                  {links.map((link) => (
                    <li key={`${link.kind}${String(link.number)}`}>
                      {link.url === "" ? (
                        <span>#{link.number}</span>
                      ) : (
                        <button
                          type="button"
                          className="item-sheet__link"
                          data-testid={`repo-item-sheet-link-${String(link.number)}`}
                          onClick={() => {
                            void openUrl(link.url).catch(() => undefined);
                          }}
                        >
                          #{link.number}
                        </button>
                      )}{" "}
                      <bdi>{link.title}</bdi>
                      {link.checks !== null && (
                        <span
                          className={`item-sheet__checks item-sheet__checks--${link.checks}`}
                          data-testid={`repo-item-sheet-checks-${String(link.number)}`}
                        >
                          {t(CHECKS_TEXT[link.checks])}
                        </span>
                      )}
                    </li>
                  ))}
                </ul>
              </dd>
            </div>
          )}
          {item.kind === "pull" && item.checks !== null && (
            <div className="board-sheet__fact">
              <dt>{t("repoItems.kindPull")}</dt>
              <dd>
                <span className={`item-sheet__checks item-sheet__checks--${item.checks}`}>
                  {t(CHECKS_TEXT[item.checks])}
                </span>
              </dd>
            </div>
          )}
        </dl>

        {item.kind === "pull" && isOpen && (
          <PullCare
            account={item.account}
            repo={item.repo}
            number={item.number}
            reloadKey={attempt}
            onLabels={stepped}
            onNote={setNote}
          />
        )}

        <div className="board-sheet__actions item-sheet__actions">
          {questionWaiting && isOpen && (
            <Button variant="primary" onClick={onAnswer} data-testid="repo-item-sheet-answer">
              {t("repoItems.answer")}
            </Button>
          )}
          <Button
            variant="secondary"
            // An issue opened by number learns its address with the thread.
            disabled={forgeUrl === ""}
            onClick={() => {
              void openUrl(forgeUrl).catch(() => undefined);
            }}
            data-testid="repo-item-sheet-forge"
          >
            <Icon name="external" />
            {t("repoItems.openForge")}
          </Button>
          {thread !== null && (
            <Button
              variant="secondary"
              aria-disabled={acting}
              aria-busy={acting}
              ref={toggleButton}
              onClick={toggleOpen}
              data-testid="repo-item-sheet-toggle"
            >
              {t(
                !isOpen
                  ? "repoItems.reopen"
                  : item.kind === "pull"
                    ? "repoItems.closePull"
                    : "repoItems.closeIssue",
              )}
            </Button>
          )}
          {thread !== null && item.kind === "issue" && (
            <Button
              variant="secondary"
              onClick={() => {
                setLabelsOpen(true);
              }}
              data-testid="repo-item-sheet-labels-edit"
            >
              {t("repoItems.editLabels")}
            </Button>
          )}
          {thread !== null && reply !== null && (
            <Button
              variant="secondary"
              onClick={() => {
                setReplyOpen(true);
              }}
              data-testid="repo-item-sheet-reply"
            >
              <Icon name="chat" />
              {t("reply.open")}
            </Button>
          )}
        </div>
        {actError !== null && (
          <ErrorBar
            message={t("repoItems.actFailed", { reason: errorText(actError, CLOSE_ERROR_KEYS) })}
            actionLabel={t("repoItems.retry")}
            onAction={toggleOpen}
            testId="repo-item-sheet-act-error"
          />
        )}
        <p className="visually-hidden" role="status" aria-live="polite">
          {note}
        </p>

        {load.state === "loading" && (
          <p className="board-sheet__none" data-testid="repo-item-sheet-loading">
            {t("repoItems.sheetLoading")}
          </p>
        )}
        {load.state === "failed" && (
          <ErrorBar
            message={t("repoItems.sheetLoadFailed", { reason: loadErrorText(load.error) })}
            actionLabel={t("repoItems.retry")}
            onAction={reload}
            testId="repo-item-sheet-error"
          />
        )}
        {thread !== null && (
          <>
            <section
              className="item-sheet__section"
              aria-labelledby={`${uid}-desc`}
              data-testid="repo-item-sheet-description"
            >
              <h3 className="item-sheet__heading" id={`${uid}-desc`}>
                {t("repoItems.description")}
              </h3>
              {thread.issue.body.trim() === "" ? (
                <p className="board-sheet__none">{t("repoItems.noBody")}</p>
              ) : (
                <>
                  <Markdown text={thread.issue.body} withoutQuestions testId="repo-item-body" />
                  {bodyQuestions[0]?.questions.map((block) => (
                    <QuestionCard
                      key={block.id}
                      block={block}
                      open={!answeredIds.has(block.id)}
                      testId={`repo-item-body-question-${block.id}`}
                    />
                  ))}
                </>
              )}
            </section>

            <section
              className="item-sheet__section"
              aria-labelledby={`${uid}-thread`}
              data-testid="repo-item-sheet-comments"
            >
              <h3 className="item-sheet__heading" id={`${uid}-thread`}>
                {t("repoItems.comments")}
                <span className="overview__count">{entries.length}</span>
              </h3>
              {entries.length === 0 ? (
                <p className="board-sheet__none">{t("repoItems.noComments")}</p>
              ) : (
                <ol className="item-sheet__thread" data-testid="repo-item-thread">
                  {entries.map((entry, i) => (
                    <li
                      key={entry.comment.id}
                      className="item-sheet__comment"
                      data-testid={`repo-item-comment-${String(i)}`}
                    >
                      <p className="item-sheet__comment-head">
                        <bdi>{entry.comment.author}</bdi> ·{" "}
                        {formatAge(Math.max(0, now - Date.parse(entry.comment.created_at)))}
                      </p>
                      {entry.answer !== undefined ? (
                        <div
                          className="item-sheet__card item-sheet__card--answer"
                          data-testid={`repo-item-answer-${String(i)}`}
                        >
                          <p className="item-sheet__card-head">{t("repoItems.answerCard")}</p>
                          <ul className="detail-chips">
                            {answerChips(entry.answer.entries, chipWord).map((chip) => (
                              <li key={chip} className="detail-chip">
                                {chip}
                              </li>
                            ))}
                          </ul>
                          {entry.answer.freeText !== "" && (
                            <Markdown
                              text={entry.answer.freeText}
                              withoutQuestions
                              testId={`repo-item-answer-${String(i)}-text`}
                            />
                          )}
                        </div>
                      ) : (
                        <>
                          <Markdown
                            text={entry.comment.body}
                            withoutQuestions
                            testId={`repo-item-comment-${String(i)}-body`}
                          />
                          {entry.questions.map((block) => (
                            <QuestionCard
                              key={block.id}
                              block={block}
                              open={entry.unanswered.includes(block.id)}
                              testId={`repo-item-question-${block.id}`}
                            />
                          ))}
                        </>
                      )}
                    </li>
                  ))}
                </ol>
              )}
            </section>

            <form
              className="item-sheet__composer"
              data-testid="repo-item-composer"
              onSubmit={(event) => {
                event.preventDefault();
                send();
              }}
            >
              <div className="item-sheet__composer-head">
                <label className="item-sheet__heading" id={`${draftId}-label`} htmlFor={draftId}>
                  {t("repoItems.composerLabel")}
                </label>
                <div className="item-sheet__tabs" role="group">
                  {([false, true] as const).map((on) => (
                    <button
                      key={String(on)}
                      type="button"
                      className="item-sheet__tab"
                      aria-pressed={preview === on}
                      onClick={() => {
                        setPreview(on);
                      }}
                      data-testid={`repo-item-composer-${on ? "preview" : "write"}`}
                    >
                      {t(on ? "repoItems.preview" : "repoItems.write")}
                    </button>
                  ))}
                </div>
              </div>
              {preview ? (
                <div className="item-sheet__preview" data-testid="repo-item-composer-rendered">
                  {draft.trim() === "" ? (
                    <p className="board-sheet__none">{t("repoItems.previewEmpty")}</p>
                  ) : (
                    <Markdown text={draft} withoutQuestions={false} testId="repo-item-preview" />
                  )}
                </div>
              ) : (
                <MarkdownEditor
                  id={draftId}
                  labelledBy={`${draftId}-label`}
                  describedBy={hintId}
                  value={draft}
                  disabled={sending}
                  compact
                  onChange={setDraft}
                  onSubmit={send}
                  testId="repo-item-composer-input"
                />
              )}
              <p className="item-sheet__hint" id={hintId}>
                {t("repoItems.composerHint", {
                  mod: MAC ? "⌘" : "Ctrl",
                  account: accountLabel,
                })}
              </p>
              {sendError !== null && (
                <ErrorBar
                  message={t("repoItems.sendFailed", { reason: errorText(sendError) })}
                  actionLabel={t("repoItems.retry")}
                  onAction={send}
                  testId="repo-item-composer-error"
                />
              )}
              <div className="item-sheet__composer-actions">
                <Button
                  variant="primary"
                  type="submit"
                  disabled={!canSend(draft, sending)}
                  aria-busy={sending}
                  data-testid="repo-item-composer-send"
                >
                  {t(sending ? "repoItems.sending" : "repoItems.send")}
                </Button>
              </div>
            </form>
          </>
        )}
      </div>
      {labelsOpen && (
        <LabelDialog
          target={{
            issue: target,
            label: ref,
            status: item.status ?? "open",
          }}
          onClose={() => {
            setLabelsOpen(false);
          }}
          onDone={(done) => {
            setLabelsOpen(false);
            setNote(done);
            reload();
          }}
        />
      )}
      {/* Not tied to the thread: the reload after posting must not close the reply sheet. */}
      {replyOpen && (
        <ReplyDialog
          item={item}
          open={isOpen}
          openPulls={links.filter((l) => l.kind === "pull").length}
          releases={releases}
          onClose={() => {
            setReplyOpen(false);
          }}
          onPosted={(done) => {
            setNote(done);
            reload();
          }}
        />
      )}
    </dialog>
  );
}

/** Shape for reading the description like a comment (question blocks only). */
const COMMENT_STUB = { id: 0, author: "", body: "", created_at: "", html_url: "" };
