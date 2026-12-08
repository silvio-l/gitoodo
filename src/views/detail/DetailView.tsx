import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { answerQuestion, closeIssue, openUrl, postComment, type IssueTarget } from "../../core/api";
import type { QuestionEntry } from "../../core/types";
import { track } from "../../core/usage";
import { isEditableTarget } from "../../core/contextMenu";
import { formatAge, formatDate, t, tFor } from "../../i18n";
import type { AnswerValue, Question, QuestionBlock } from "../../question/types";
import { alreadyAnsweredBy } from "../../state/answerMarks";
import { useAnswered } from "../../state/answered";
import { useViewPrefs } from "../../state/listPrefs";
import { useRouter, type ItemRef } from "../../state/router";
import { useSupport } from "../../state/support";
import { useNow, useSync } from "../../state/sync";
import { Bar } from "../../ui/Bar";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { NoteField } from "../../ui/NoteField";
import { FileChips } from "../../ui/files/FileChips";
import { useFileIntake } from "../../ui/files/useFileIntake";
import {
  ACCEPT,
  attachmentSupport,
  newFileId,
  previewUrl,
  refusalText,
  takeFiles,
  type TaskFile,
} from "../overview/taskFiles";
import { fromFile, type IncomingFile } from "../overview/taskDrop";
import { clearFiles, fileArgs, loadFiles, saveFiles } from "./answerFiles";
import { matchShortcut } from "../../ui/shortcuts";
import { listOrder, nextOpenQuestion, shownQuestions } from "../questions/model";
import { clearDraft, loadDraft, saveDraft, type Draft } from "./draft";
import { AiPromptButton, useAiPrompt } from "./AiPromptButton";
import {
  AssistConsentDialog,
  AssistHint,
  AssistPanel,
  AssistSummaryToggle,
  AssistToggle,
  useAssist,
} from "./AssistPanel";
import { composeExtra, FREE_COMMENT_NUMBER } from "./assist";
import { forgeLang } from "./forgeLang";
import { bodyKind } from "./markdown";
import { Markdown } from "./MarkdownText";
import { BlockExplanation } from "./BlockExplanation";
import { blockExplanation } from "./explain";
import { loadOpenNext, saveOpenNext } from "./nextPref";
import {
  answerChips,
  chipWord,
  answerEntries,
  unansweredNumbers,
  applyRecommendations,
  chosenCount,
  currentBlock,
  hasRecommendations,
  isRecommended,
  keepFirstOption,
  isExplaining,
  isOther,
  setExplain,
  setOther,
  setText,
  setYesNo,
  toggleOption,
  toCoreAnswers,
  type Selection,
} from "./model";
import { CLOSE_ERROR_KEYS, errorText } from "./errors";
import { Button } from "../../ui/Button";
import { useSheetAnswered } from "../shell/layout";
import { ForwardDialog } from "../questions/ForwardDialog";
import { isTask } from "../questions/tasks";
import { TaskCard } from "./TaskCard";
import { IssueTerminalButton } from "./IssueTerminal";
import { forwardableCount } from "../questions/forwardModel";
import "./DetailView.css";
import { useSingleKeys } from "../../ui/useSingleKeys";
import { InlineText } from "../../ui/InlineText";
import { leaveField } from "../../ui/leaveField";

const HOUR = 3_600_000;

const IS_MAC = navigator.platform.toLowerCase().includes("mac");

/** Same age steps as the list rows: < 1 h, < 1 day, older. */
function barStep(ageMs: number): 1 | 2 | 3 {
  if (ageMs < HOUR) return 1;
  if (ageMs < 24 * HOUR) return 2;
  return 3;
}

function formatDeadline(iso: string): string {
  const date = new Date(`${iso}T00:00:00`);
  if (Number.isNaN(date.getTime())) return iso;
  return formatDate(date);
}

function isTyping(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.tagName === "TEXTAREA" || target.tagName === "INPUT" || target.isContentEditable)
  );
}

function open(url: string) {
  void openUrl(url).catch(() => {
    // The core rejects non-http(s) URLs; nothing else to do here.
  });
}

/** The ink check circle: recommendation / confirmed. */
function CheckCircle() {
  return (
    <svg className="check-circle" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <circle cx="8" cy="8" r="8" fill="var(--color-check)" />
      <path
        d="M4.6 8.2 7 10.5l4.4-4.6"
        fill="none"
        stroke="var(--color-bg)"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function Recommended() {
  return (
    <span className="detail-option__recommended">
      <CheckCircle />
      {t("detail.recommended")}
    </span>
  );
}

function QuestionBlockView({
  question,
  selection,
  onChange,
  assistToggle,
  assistPanel,
}: {
  readonly question: Question;
  readonly selection: Selection;
  readonly onChange: (next: Selection) => void;
  /** "Discuss with AI" (#338), next to "Explain in more detail"; absent without the agent. */
  readonly assistToggle?: ReactNode;
  /** The open AI chat of this question. */
  readonly assistPanel?: ReactNode;
}) {
  const n = String(question.number);
  const labelId = useId();
  const value = selection[question.number];
  const count = chosenCount(question, selection);
  const explaining = isExplaining(question, selection);
  const explainNote = value?.kind === "explain" ? value.note : "";
  const other = isOther(question, selection);
  const otherText = value?.kind === "other" ? value.text : "";
  // A single choice adds options only on purpose: the toggle, or Cmd/Ctrl-click. With more than
  // one option chosen it stays in that mode, so a plain click never silently drops the others.
  const [combineFlag, setCombineFlag] = useState(() => count > 1);
  // The text of "none of these" takes the focus only when the person picks it here: a restored
  // draft must not pull the focus off the sheet heading when the question opens (#1598).
  const [otherPicked, setOtherPicked] = useState(false);
  const combining = question.kind === "single" && (combineFlag || count > 1);
  const showCombine = question.kind === "single" && (count > 0 || combining);

  return (
    <section
      className="detail-question"
      aria-labelledby={labelId}
      data-testid={`detail-question-${n}`}
    >
      <h3 className="detail-question__head" id={labelId} data-testid={`detail-question-${n}-head`}>
        <span className="detail-question__number" aria-hidden="true">
          {n}
        </span>
        <span className="visually-hidden">{t("detail.questionLabel", { number: n })}: </span>
        <span className="detail-question__text" dir="auto">
          <InlineText text={question.text} />
        </span>
      </h3>
      {question.kind === "multiple" && (
        <p className="detail-question__hint">{t("detail.multiple")}</p>
      )}

      {(question.kind === "single" || question.kind === "multiple") && (
        <div className="detail-options" role="group" aria-labelledby={labelId}>
          {question.options.map((option) => {
            const chosen = value?.kind === "choice" && value.keys.includes(option.key);
            return (
              <button
                key={option.key}
                type="button"
                className={`detail-option${chosen ? " detail-option--chosen" : ""}`}
                aria-pressed={chosen}
                data-answer-control
                onClick={(event) => {
                  const add =
                    question.kind === "single" && (combining || event.metaKey || event.ctrlKey);
                  const next = toggleOption(question, selection, option.key, add);
                  if (add && chosenCount(question, next) > 1) setCombineFlag(true);
                  onChange(next);
                }}
                data-testid={`detail-option-${n}-${option.key}`}
              >
                <span className="detail-option__key">{option.key}</span>
                <span className="detail-option__body">
                  <span className="detail-option__label" dir="auto">
                    <InlineText text={option.label} />
                  </span>
                  {option.consequence !== undefined && (
                    <span className="detail-option__consequence" dir="auto">
                      <InlineText text={option.consequence} />
                    </span>
                  )}
                </span>
                {isRecommended(question, option.key) && <Recommended />}
              </button>
            );
          })}
          <button
            type="button"
            className={`detail-option detail-option--other${other ? " detail-option--chosen" : ""}`}
            aria-pressed={other}
            data-answer-control
            onClick={() => {
              setCombineFlag(false);
              setOtherPicked(!other);
              onChange(setOther(question, selection, !other, otherText));
            }}
            data-testid={`detail-other-${n}`}
          >
            <span className="detail-option__key" aria-hidden="true">
              <Icon name="chat" />
            </span>
            <span className="detail-option__body">
              <span className="detail-option__label">{t("detail.other")}</span>
            </span>
          </button>
          {other && (
            <textarea
              className="input detail-textarea detail-other__text"
              rows={2}
              aria-label={t("detail.otherText")}
              placeholder={t("detail.otherText")}
              dir="auto"
              value={otherText}
              autoFocus={otherPicked}
              data-answer-control
              onChange={(event) => {
                onChange(setOther(question, selection, true, event.target.value));
              }}
              data-testid={`detail-other-text-${n}`}
            />
          )}
        </div>
      )}

      {showCombine && (
        <div className="detail-combine">
          <button
            type="button"
            className={`detail-combine__toggle${combining ? " detail-combine__toggle--on" : ""}`}
            aria-pressed={combining}
            onClick={() => {
              if (combining) {
                setCombineFlag(false);
                onChange(keepFirstOption(question, selection));
              } else {
                setCombineFlag(true);
              }
            }}
            data-testid={`detail-combine-${n}`}
          >
            <Icon name={combining ? "check" : "plus"} />
            {t("detail.combine")}
          </button>
          <span className="detail-combine__hint">
            {t("detail.combineHint", { key: IS_MAC ? "⌘" : "Ctrl" })}
          </span>
        </div>
      )}

      {question.kind === "yesno" && (
        <div className="detail-segments" role="group" aria-labelledby={labelId}>
          {(["yes", "no"] as const).map((answer) => {
            const chosen = value?.kind === "yesno" && value.value === answer;
            return (
              <button
                key={answer}
                type="button"
                className={`detail-segment${chosen ? " detail-segment--chosen" : ""}`}
                aria-pressed={chosen}
                data-answer-control
                onClick={() => {
                  onChange(setYesNo(question, selection, answer));
                }}
                data-testid={`detail-yesno-${n}-${answer === "yes" ? "ja" : "nein"}`}
              >
                {t(answer === "yes" ? "detail.yes" : "detail.no")}
                {isRecommended(question, answer) && <Recommended />}
              </button>
            );
          })}
        </div>
      )}

      {question.kind === "text" && (
        <textarea
          className="input detail-textarea"
          rows={2}
          aria-labelledby={labelId}
          placeholder={t("detail.textPlaceholder")}
          value={value?.kind === "text" ? value.text : ""}
          data-answer-control
          onChange={(event) => {
            onChange(setText(question, selection, event.target.value));
          }}
          data-testid={`detail-text-${n}`}
        />
      )}

      <div className="detail-explain">
        <div className="detail-explain__row">
          <button
            type="button"
            className={`detail-explain__toggle${explaining ? " detail-explain__toggle--on" : ""}`}
            aria-pressed={explaining}
            onClick={() => {
              onChange(setExplain(question, selection, !explaining));
            }}
            data-testid={`detail-explain-${n}`}
          >
            <Icon name="help" />
            {t("detail.explain")}
          </button>
          {assistToggle}
        </div>
        {explaining && (
          <input
            type="text"
            className="detail-explain__note"
            aria-label={t("detail.explainNote")}
            placeholder={t("detail.explainNote")}
            value={explainNote}
            onChange={(event) => {
              onChange(setExplain(question, selection, true, event.target.value));
            }}
            data-testid={`detail-explain-note-${n}`}
          />
        )}
      </div>
      {assistPanel}
    </section>
  );
}

/**
 * Decides on the whole issue instead of one question (#243): closes it, optionally with a reason
 * that is posted first. Kept apart from the question options and confirmed before anything is sent.
 */
function CloseIssueAction({
  target,
  onClosed,
}: {
  readonly target: IssueTarget;
  readonly onClosed: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [reason, setReason] = useState("");
  const [closing, setClosing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const reasonId = useId();

  const confirm = async () => {
    if (closing) return;
    setClosing(true);
    setError(null);
    try {
      const trimmed = reason.trim();
      await closeIssue(target, trimmed === "" ? null : trimmed);
      onClosed();
    } catch (err) {
      setError(errorText(err, CLOSE_ERROR_KEYS));
      setClosing(false);
    }
  };

  // Cancelled, the confirmation leaves with the focused field or button: the focus goes back to
  // "Close issue …" instead of falling to the page (#1158).
  const toggle = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  useEffect(() => {
    if (open || !refocus.current) return;
    refocus.current = false;
    toggle.current?.focus();
  }, [open]);
  const cancel = () => {
    refocus.current = true;
    setOpen(false);
    setError(null);
  };

  if (!open) {
    return (
      <section className="detail-issue-action" data-testid="detail-issue-action">
        <p className="detail-issue-action__label">{t("detail.issueAction")}</p>
        <Button
          ref={toggle}
          variant="secondary"
          onClick={() => {
            setOpen(true);
          }}
          data-testid="detail-close-issue"
        >
          <Icon name="close" />
          {t("detail.closeIssue")}
        </Button>
      </section>
    );
  }

  return (
    <section
      className="detail-issue-action detail-issue-action--open"
      data-testid="detail-close-panel"
    >
      <p className="detail-issue-action__label">{t("detail.issueAction")}</p>
      <p className="detail-issue-action__hint">{t("detail.closeHint")}</p>
      <label className="detail-field__label" htmlFor={reasonId}>
        {t("detail.closeReason")}
      </label>
      <textarea
        id={reasonId}
        className="input detail-textarea"
        rows={2}
        placeholder={t("detail.closeReasonPlaceholder")}
        value={reason}
        disabled={closing}
        onChange={(event) => {
          setReason(event.target.value);
        }}
        onKeyDown={(event) => {
          // The card's own Cmd/Ctrl+Enter sends the answer; inside this field it must not.
          if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
            event.preventDefault();
            void confirm();
          } else if (event.key === "Escape") {
            event.preventDefault();
            cancel();
          }
        }}
        autoFocus
        data-testid="detail-close-reason"
      />
      {error !== null && (
        <div className="detail-issue-action__error">
          <ErrorBar
            message={error}
            actionLabel={t("detail.retry")}
            onAction={() => {
              void confirm();
            }}
            log
            testId="detail-close-error"
          />
        </div>
      )}
      <div className="detail-issue-action__buttons">
        <Button
          variant="secondary"
          onClick={cancel}
          busy={closing}
          data-testid="detail-close-cancel"
        >
          {t("detail.closeCancel")}
        </Button>
        <Button
          variant="primary"
          onClick={() => {
            void confirm();
          }}
          disabled={closing}
          aria-busy={closing}
          data-testid="detail-close-confirm"
        >
          {closing ? t("detail.closing") : t("detail.closeConfirm")}
        </Button>
      </div>
    </section>
  );
}

const MOD = IS_MAC ? "⌘" : "Ctrl+";

/**
 * The files of an answer (#2196) below its note: the chips, why a file was not taken, and
 * "Attach file" with the ways in. A forge without issue files (GitHub) offers no button; a paste
 * or drop there says why it is not taken.
 */
function AnswerFiles({
  files,
  problem,
  support,
  disabled,
  picker,
  onPick,
  onRemove,
}: {
  readonly files: readonly TaskFile[];
  readonly problem: readonly string[];
  readonly support: boolean;
  readonly disabled: boolean;
  readonly picker: RefObject<HTMLInputElement | null>;
  readonly onPick: (files: readonly File[]) => void;
  readonly onRemove: (file: TaskFile) => void;
}) {
  const hintId = useId();
  return (
    <div className="detail-files" data-testid="detail-files">
      <FileChips
        files={files}
        label={t("newTask.files")}
        disabled={disabled}
        onRemove={onRemove}
        testId="detail"
      />
      {problem.length > 0 && <ErrorBar message={problem.join(" ")} testId="detail-file-error" />}
      {support && (
        <div className="detail-files__tools">
          <Button
            variant="secondary"
            disabled={disabled}
            title={t("detail.attachHint", { mod: MOD })}
            aria-describedby={hintId}
            onClick={() => picker.current?.click()}
            data-testid="detail-attach"
          >
            <Icon name="paperclip" />
            {t("newTask.attach")}
          </Button>
          <span className="detail-files__hint" aria-hidden="true">
            {t("newTask.pasteHint", { mod: MOD })}
          </span>
          <span className="visually-hidden" id={hintId}>
            {t("detail.attachHint", { mod: MOD })}
          </span>
          <input
            ref={picker}
            type="file"
            multiple
            accept={ACCEPT}
            hidden
            onChange={(event) => {
              onPick([...(event.target.files ?? [])]);
              event.target.value = "";
            }}
            data-testid="detail-picker"
          />
        </div>
      )}
    </div>
  );
}

function QuestionCard({
  item,
  entry,
  onBack,
  nextAfter,
  onOpen,
}: {
  readonly item: ItemRef;
  readonly entry: QuestionEntry;
  readonly onBack: () => void;
  /** Next open question of "Fragen an mich" after this one, or `null` if none is left (#245). */
  readonly nextAfter: (item: ItemRef) => ItemRef | null;
  readonly onOpen: (item: ItemRef) => void;
}) {
  const now = useNow();
  const { markAnswered, markSending, markAlreadyAnswered, markClosed } = useAnswered();
  const noteAnswered = useSheetAnswered();
  const { recordSuccess } = useSupport();
  const [draft, setDraft] = useState<Draft>(() => loadDraft(item));
  // The answer's files (#2196): kept in memory, so a failed send brings them back.
  const [files, setFiles] = useState<readonly TaskFile[]>(() => loadFiles(item));
  const [fileProblem, setFileProblem] = useState<readonly string[]>([]);
  const viewRef = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [openNext, setOpenNext] = useState(loadOpenNext);
  const cardRef = useRef<HTMLDivElement>(null);
  const freeId = useId();

  const block: QuestionBlock | undefined = currentBlock(entry.blocks);
  const entries = useMemo(
    () => (block === undefined ? [] : answerEntries(block, draft.selection)),
    [block, draft.selection],
  );
  // Not memoised: the words follow the app language.
  const chips = answerChips(entries, chipWord);
  // A partial answer is valid, but the person should see what stays open (#1314).
  const unanswered =
    block === undefined || entries.length === 0 ? [] : unansweredNumbers(block, entries);
  // Spoken after a choice (#1163): WebKit does not announce a pressed option's new state, so the
  // chosen answers go to a polite status. Typed text stays out of it, it would speak every key.
  const spokenChips = answerChips(
    entries.filter((e) => e.value.kind !== "text"),
    chipWord,
  );
  const target = useMemo<IssueTarget>(() => ({ ...item, kind: entry.kind }), [item, entry.kind]);
  const aiPrompt = useAiPrompt(target, entry, block);
  const { accounts } = useSync();
  const me = accounts.find((a) => a.id === item.account)?.login;
  const [forwarding, setForwarding] = useState(false);
  const copyAiPrompt = aiPrompt.copy;
  const applyDraft = useCallback(
    (number: number, value: AnswerValue) => {
      setDraft((current) =>
        block === undefined && value.kind === "text"
          ? { ...current, free: value.text }
          : { ...current, selection: { ...current.selection, [number]: value } },
      );
    },
    [block],
  );
  const assist = useAssist(target, entry, block, applyDraft);
  const assistPanelId = useId();
  const canSend = !sending && (block === undefined ? draft.free.trim() !== "" : entries.length > 0);

  useEffect(() => {
    saveDraft(item, draft);
  }, [item, draft]);
  // The newest files, for a reader or a second paste that finishes before the next render.
  const heldFiles = useRef(files);
  useEffect(() => {
    heldFiles.current = files;
    saveFiles(item, files);
  }, [item, files]);

  const support = attachmentSupport(accounts.find((a) => a.id === item.account)?.kind);
  // Every way in (picker, paste, drop) ends here: the limits and messages of a new task.
  const addIncoming = (incoming: readonly IncomingFile[]) => {
    if (incoming.length === 0 || sending || block === undefined) return;
    if (support === "none") {
      setFileProblem([t("newTask.attachNone", { forge: t("settings.forgeGithub") })]);
      return;
    }
    const { taken, refused } = takeFiles(incoming, heldFiles.current, new Date());
    setFileProblem(
      refused.map(({ name, reason }) =>
        t("newTask.fileProblem", { name: name || "?", problem: t(refusalText(reason)) }),
      ),
    );
    for (const { file, kind, name } of taken) {
      file.read().then(
        (data) => {
          const entry: TaskFile = {
            id: newFileId(),
            name,
            size: file.size,
            kind,
            data,
            preview: previewUrl(kind, data),
          };
          heldFiles.current = [...heldFiles.current, entry];
          setFiles(heldFiles.current);
        },
        () => {
          setFileProblem([
            t("newTask.fileProblem", { name, problem: t("newTask.fileUnreadable") }),
          ]);
        },
      );
    }
  };
  const intake = useFileIntake({
    target: viewRef,
    takes: () => block !== undefined && !sending,
    onFiles: addIncoming,
    pasteField: () =>
      cardRef.current?.querySelector<HTMLTextAreaElement>('[data-testid="detail-extra"]')?.focus(),
    below: true,
  });

  const update = useCallback((change: Partial<Draft>) => {
    setDraft((current) => ({ ...current, ...change }));
  }, []);

  const send = useCallback(async () => {
    if (!canSend) return;
    setSending(true);
    setError(null);
    // The card leaves the list and the sheet moves on the moment the answer goes out, not after
    // the forge confirmed it, so it cannot be answered twice meanwhile (#941). A failed post
    // brings the question back with its draft and says so.
    const next = openNext ? nextAfter(item) : null;
    const undo = markSending(item);
    // Focus moves on past the answered row when the sheet closes (#494).
    if (next === null) noteAnswered();
    if (next === null) onBack();
    else onOpen(next);
    try {
      // The fixed label of an attached summary is in the language on the forge (#980).
      const summaryLabel =
        assist.includeSummary && assist.summaries.length > 0
          ? tFor(await forgeLang(item, entry.title, entry.body), "assist.summaryLabel")
          : t("assist.summaryLabel");
      const comment =
        block === undefined
          ? await postComment(
              target,
              composeExtra(draft.free, assist.summaries, assist.includeSummary, summaryLabel) ??
                draft.free.trim(),
            )
          : await answerQuestion(
              target,
              block.id,
              toCoreAnswers(entries),
              composeExtra(draft.extra, assist.summaries, assist.includeSummary, summaryLabel),
              fileArgs(files),
            );
      // Usage statistics: where the answer came from, never what it says.
      const ai = assist.includeSummary && assist.summaries.length > 0;
      track({
        type: "question_answered",
        source: block === undefined ? (ai ? "comment_ai" : "comment") : ai ? "card_ai" : "card",
      });
      clearDraft(item);
      clearFiles(item);
      markAnswered(item, comment.created_at, openNext && next === null);
      // A posted answer is the success the voluntary support ask waits for (docs/support.md).
      recordSuccess();
    } catch (err) {
      // Answered first on a phone, in another window or on the forge (#1873): it stays away and
      // the note says where, instead of bringing the card back for a second answer.
      const by = alreadyAnsweredBy(err);
      if (by !== null) {
        clearDraft(item);
        clearFiles(item);
        markAlreadyAnswered(item, by);
        setSending(false);
        return;
      }
      undo();
      setError(errorText(err));
      setSending(false);
    }
  }, [
    canSend,
    item,
    markSending,
    markAlreadyAnswered,
    target,
    entry.title,
    entry.body,
    block,
    draft,
    files,
    entries,
    assist.summaries,
    assist.includeSummary,
    markAnswered,
    noteAnswered,
    recordSuccess,
    onBack,
    openNext,
    nextAfter,
    onOpen,
  ]);

  const closed = useCallback(() => {
    // The core already dropped the issue from "questions to me" and republished the counters.
    clearDraft(item);
    markClosed();
    onBack();
  }, [item, markClosed, onBack]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      const typing = isTyping(event.target);
      const id = matchShortcut(event, "detail", { mac: false, typing });
      if (id === null) return;
      event.preventDefault();
      switch (id) {
        case "detail.send":
          void send();
          break;
        case "detail.back":
          if (typing && isEditableTarget(event.target as HTMLElement))
            leaveField(event.target as HTMLElement);
          else onBack();
          break;
        case "detail.reply":
          cardRef.current?.querySelector<HTMLElement>("[data-answer-control]")?.focus();
          break;
        case "detail.open":
          open(entry.url);
          break;
        case "detail.copyPrompt":
          void copyAiPrompt();
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [send, onBack, entry.url, copyAiPrompt]);

  const singleKeys = useSingleKeys();
  const age = Math.max(0, now - Date.parse(entry.waiting_since));
  const lastComment = entry.comments.at(-1);
  const explanation = block === undefined ? null : blockExplanation(entry, block.id);
  const sendHint = navigator.platform.toLowerCase().includes("mac") ? "⌘↩" : "Ctrl+↩";
  const shortcut = navigator.platform.toLowerCase().includes("mac")
    ? "Meta+Enter"
    : "Control+Enter";

  return (
    <div className="detail-view" data-testid="detail-view" ref={viewRef} {...intake.dropProps}>
      <div className="detail-view__scroll" ref={cardRef}>
        <div className="detail-toolbar">
          <Button
            variant="secondary"
            onClick={() => {
              open(entry.url);
            }}
            aria-keyshortcuts={singleKeys ? "O" : undefined}
            data-testid="detail-open-browser"
          >
            <Icon name="external" />
            {t("detail.openInBrowser")}
          </Button>
          <AiPromptButton
            status={aiPrompt.status}
            onCopy={() => {
              void copyAiPrompt();
            }}
          />
          <IssueTerminalButton item={item} entry={entry} block={block} />
          {forwardableCount(entry, me) > 0 && (
            <Button
              variant="secondary"
              onClick={() => {
                setForwarding(true);
              }}
              data-testid="detail-forward"
            >
              <Icon name="forward" />
              {t("questions.actionForward")}
            </Button>
          )}
        </div>
        {forwarding && (
          <ForwardDialog
            target={target}
            title={entry.title}
            me={me}
            onDone={(result) => {
              setForwarding(false);
              const next = openNext ? nextAfter(item) : null;
              if (next === null) noteAnswered();
              markAnswered(item, result.comment.created_at, openNext && next === null);
              if (next === null) onBack();
              else onOpen(next);
            }}
            onClose={() => {
              setForwarding(false);
            }}
          />
        )}

        <header className="detail-header" data-testid="detail-header">
          <p className="detail-header__repo" data-testid="detail-repo">
            <span className="detail-header__repo-name">
              {entry.repo} #{entry.number}
            </span>
          </p>
          <p className="detail-header__byline">
            {t("detail.byline", { author: entry.last_commenter, age: formatAge(age) })}
          </p>
          <h2 className="detail-header__title" data-testid="detail-title">
            <Bar tone="waiting" step={barStep(age)} />
            <span className="detail-header__title-text" dir="auto">
              {entry.title}
            </span>
          </h2>
          {block !== undefined && block.context.length > 0 && (
            <div className="detail-header__context" dir="auto" data-testid="detail-block-context">
              {block.context.join("\n")}
            </div>
          )}
          {explanation !== null && <BlockExplanation text={explanation} />}
          {block !== undefined && block.origin !== "strict" && (
            <p className="detail-header__origin" data-testid="detail-origin-hint">
              {t("detail.originHint")}
            </p>
          )}
          {block?.deadline !== undefined && (
            <p className="detail-header__deadline" data-testid="detail-deadline">
              {t("detail.deadline", { date: formatDeadline(block.deadline) })}
            </p>
          )}
        </header>

        {error !== null && (
          <div className="detail-error">
            <ErrorBar
              message={error}
              actionLabel={t("detail.retry")}
              onAction={() => {
                void send();
              }}
              log
              testId="detail-error"
            />
          </div>
        )}

        {block !== undefined ? (
          <>
            {hasRecommendations(block) && (
              <Button
                variant="secondary"
                className="detail-apply"
                onClick={() => {
                  update({ selection: applyRecommendations(block, draft.selection) });
                }}
                data-testid="detail-apply-recommendations"
              >
                <CheckCircle />
                {t("detail.applyRecommendations")}
              </Button>
            )}
            <div className="detail-questions">
              {block.questions.map((question) => (
                <QuestionBlockView
                  key={question.number}
                  question={question}
                  selection={draft.selection}
                  onChange={(selection) => {
                    update({ selection });
                  }}
                  assistToggle={
                    assist.mode === "ready" || assist.mode === "consent_needed" ? (
                      <AssistToggle
                        number={question.number}
                        open={assist.openFor === question.number}
                        panelId={assistPanelId}
                        onToggle={() => {
                          assist.toggle(question.number);
                        }}
                      />
                    ) : undefined
                  }
                  assistPanel={
                    assist.openFor === question.number ? (
                      <AssistPanel
                        id={assistPanelId}
                        number={question.number}
                        assist={assist}
                        canSend={canSend}
                        sending={sending}
                        onSend={() => {
                          void send();
                        }}
                      />
                    ) : undefined
                  }
                />
              ))}
            </div>
            <AssistHint assist={assist} />
            <AssistConsentDialog assist={assist} />
            <div className={`detail-field${intake.dragging ? " detail-field--drop" : ""}`}>
              <NoteField
                value={draft.extra}
                onChange={(extra) => {
                  update({ extra });
                }}
                onSubmit={() => {
                  void send();
                }}
                disabled={sending}
                placeholder={t("detail.extraPlaceholder")}
                testId="detail-extra"
              >
                <AssistSummaryToggle assist={assist} />
              </NoteField>
              {intake.dragging && (
                <div className="detail-files__drop" aria-hidden="true" data-testid="detail-drop">
                  {t("detail.dropFiles")}
                </div>
              )}
              <AnswerFiles
                files={files}
                problem={fileProblem}
                support={support !== "none"}
                disabled={sending}
                picker={picker}
                onPick={(picked) => {
                  addIncoming(picked.map(fromFile));
                }}
                onRemove={(file) => {
                  setFiles((held) => held.filter((f) => f.id !== file.id));
                  setFileProblem([]);
                }}
              />
            </div>
          </>
        ) : (
          <>
            <section className="detail-free" data-testid="detail-free">
              <p className="detail-free__label">
                {lastComment !== undefined ? t("detail.lastComment") : t("detail.issueText")}
                {lastComment !== undefined && (
                  <span className="detail-free__meta">
                    {" · "}
                    {lastComment.author}
                  </span>
                )}
              </p>
              <Markdown
                text={lastComment?.body ?? entry.body}
                withoutQuestions={false}
                testId="detail-last-comment"
              />
            </section>
            <div className="detail-field">
              <label className="detail-field__label" htmlFor={freeId}>
                {t("detail.answer")}
              </label>
              <p className="detail-field__hint">{t("detail.freeHint")}</p>
              <textarea
                id={freeId}
                className="input detail-textarea"
                rows={4}
                placeholder={t("detail.freePlaceholder")}
                value={draft.free}
                data-answer-control
                onChange={(event) => {
                  update({ free: event.target.value });
                }}
                data-testid="detail-free-text"
              />
              {(assist.mode === "ready" || assist.mode === "consent_needed") && (
                <AssistToggle
                  number="free"
                  open={assist.openFor === FREE_COMMENT_NUMBER}
                  panelId={assistPanelId}
                  onToggle={() => {
                    assist.toggle(FREE_COMMENT_NUMBER);
                  }}
                />
              )}
              {assist.openFor === FREE_COMMENT_NUMBER && (
                <AssistPanel
                  id={assistPanelId}
                  number={FREE_COMMENT_NUMBER}
                  freeComment
                  assist={assist}
                  canSend={canSend}
                  sending={sending}
                  onSend={() => {
                    void send();
                  }}
                />
              )}
              <AssistSummaryToggle assist={assist} />
            </div>
            <AssistHint assist={assist} />
            <AssistConsentDialog assist={assist} />
          </>
        )}

        <CloseIssueAction target={target} onClosed={closed} />

        <details className="detail-context" data-testid="detail-context">
          <summary className="detail-context__summary" data-testid="detail-context-toggle">
            {t("detail.context")}
          </summary>
          <div className="detail-context__body">
            {/* A body of only question blocks has nothing beyond the card above. */}
            {bodyKind(entry.body) !== "questionsOnly" && (
              <>
                <p className="detail-context__label">{t("detail.issueText")}</p>
                {bodyKind(entry.body) === "empty" ? (
                  <p className="detail-context__empty">{t("detail.emptyBody")}</p>
                ) : (
                  <Markdown text={entry.body} withoutQuestions testId="detail-body" />
                )}
              </>
            )}
            {entry.comments.map((comment, i) => (
              <article
                key={comment.id}
                className="detail-comment"
                data-testid={`detail-comment-${String(i)}`}
              >
                <p className="detail-context__label">
                  {comment.author} · {formatAge(Math.max(0, now - Date.parse(comment.created_at)))}
                </p>
                <Markdown
                  text={comment.body}
                  withoutQuestions
                  testId={`detail-comment-${String(i)}-body`}
                />
              </article>
            ))}
          </div>
        </details>
      </div>

      <footer className="detail-footer" data-testid="detail-footer">
        <div className="detail-footer__answer">
          {block !== undefined && (
            <>
              <span className="visually-hidden" role="status" data-testid="detail-chips-status">
                {spokenChips.length === 0 ? "" : `${t("detail.answer")}: ${spokenChips.join(", ")}`}
              </span>
              <span className="detail-footer__label">{t("detail.answer")}</span>
              {chips.length === 0 ? (
                <span className="detail-footer__empty" data-testid="detail-chips">
                  {t("detail.noAnswer")}
                </span>
              ) : (
                <ul className="detail-chips" data-testid="detail-chips">
                  {chips.map((chip) => (
                    <li key={chip} className="detail-chip">
                      {chip}
                    </li>
                  ))}
                </ul>
              )}
              {unanswered.length > 0 && (
                <span className="detail-footer__empty" data-testid="detail-unanswered">
                  {t("detail.unanswered", { numbers: unanswered.join(", ") })}
                </span>
              )}
            </>
          )}
        </div>
        <label className="detail-next" data-testid="detail-next">
          <input
            type="checkbox"
            className="detail-next__box"
            checked={openNext}
            onChange={(event) => {
              setOpenNext(event.target.checked);
              saveOpenNext(event.target.checked);
            }}
            data-testid="detail-next-toggle"
          />
          {t("detail.openNext")}
        </label>
        <Button
          variant="primary"
          className="detail-send"
          busy={sending}
          disabled={!sending && !canSend}
          aria-busy={sending}
          aria-keyshortcuts={shortcut}
          onClick={() => {
            void send();
          }}
          data-testid="detail-send"
        >
          {sending ? t("detail.sending") : t("detail.send")}
          {!sending && (
            <kbd className="detail-send__keys" aria-hidden="true">
              {sendHint}
            </kbd>
          )}
        </Button>
      </footer>
    </div>
  );
}

/** True if the body has nothing left to show once comments and question cards are removed. */
/** Question card of the selected issue: answer from the tray, or a free comment without a card. */
export function DetailView() {
  const { back, selected, openDetail } = useRouter();
  const { snapshots, accounts } = useSync();
  const { isAnswered } = useAnswered();
  const now = useNow();
  // The same list "Fragen an mich" shows (saved sort and filters), to pick the next question.
  const { prefs, ctx } = useViewPrefs("questions", accounts, snapshots, now);
  const ordered = useMemo(
    () =>
      listOrder(
        shownQuestions(
          snapshots,
          prefs,
          ctx,
          // "Next question" walks the questions; tasks are a separate list.
          (q) => !isTask(q.entry) && !isAnswered(q.account, q.entry),
        ),
      ),
    [snapshots, prefs, ctx, isAnswered],
  );
  const nextAfter = useCallback(
    (current: ItemRef) =>
      nextOpenQuestion(ordered, current, (q) => !isAnswered(q.account, q.entry)),
    [ordered, isAnswered],
  );
  const entry =
    selected === null
      ? undefined
      : snapshots
          .find((s) => s.account === selected.account)
          ?.questions.find((q) => q.repo === selected.repo && q.number === selected.number);
  const missing = entry === undefined;

  useEffect(() => {
    if (!missing) return undefined;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const typing = isTyping(event.target);
      if (matchShortcut(event, "detailMissing", { mac: false, typing }) !== null) back();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [missing, back]);

  if (selected === null || entry === undefined) {
    return (
      <div className="detail-view detail-view--missing" data-testid="detail-view">
        <p className="detail-missing" data-testid="detail-missing">
          {t("detail.missing")}
        </p>
      </div>
    );
  }

  const key = `${selected.account}/${selected.repo}#${String(selected.number)}`;
  if (isTask(entry)) {
    const me = accounts.find((a) => a.id === selected.account)?.login;
    return <TaskCard key={key} item={selected} entry={entry} me={me} onBack={back} />;
  }
  return (
    <QuestionCard
      key={key}
      item={selected}
      entry={entry}
      onBack={back}
      nextAfter={nextAfter}
      onOpen={openDetail}
    />
  );
}
