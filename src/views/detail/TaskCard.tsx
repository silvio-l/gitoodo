// A task for the human (an issue waiting for you without a question block): what to do, the
// acceptance checklist as real checkboxes that tick the issue's task list on the forge, and the
// way out: "Erledigt" (optionally closing the issue) or "Zurück an den Orchestrator", each with an
// optional note; on a hand-back the note is the person's instruction to the worker (#838).

import { useCallback, useEffect, useId, useMemo, useState } from "react";
import { taskToDo } from "./explain";
import { finishTask, openUrl, setTaskItem, type IssueTarget } from "../../core/api";
import type { ChecklistItem, QuestionEntry } from "../../core/types";
import { formatAge, t, tp } from "../../i18n";
import { useAnswered } from "../../state/answered";
import type { ItemRef } from "../../state/router";
import { useNow } from "../../state/sync";
import { Bar } from "../../ui/Bar";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { NoteField, submitKeys } from "../../ui/NoteField";
import { matchShortcut } from "../../ui/shortcuts";
import { isEditableTarget } from "../../core/contextMenu";
import { useSheetAnswered } from "../shell/layout";
import { progress, withChecked } from "../questions/tasks";
import { AiPromptButton, useAiPrompt } from "./AiPromptButton";
import { errorText } from "./errors";
import { bodyKind } from "./markdown";
import { Markdown } from "./MarkdownText";
import { forgeLang } from "./forgeLang";
import { loadTaskNote, saveTaskNote, taskComment, type TaskFinishing } from "./taskNote";
import { useSingleKeys } from "../../ui/useSingleKeys";
import { leaveField } from "../../ui/leaveField";

const HOUR = 3_600_000;
const CLOSE_KEY = "gitoodo.taskCloseToo";

/** Whether "Erledigt" also closes the issue; the user's last choice, off by default. */
function loadCloseToo(): boolean {
  try {
    return window.localStorage.getItem(CLOSE_KEY) === "1";
  } catch {
    return false;
  }
}

function saveCloseToo(on: boolean): void {
  try {
    if (on) window.localStorage.setItem(CLOSE_KEY, "1");
    else window.localStorage.removeItem(CLOSE_KEY);
  } catch {
    // Storage blocked: the choice then holds only for this card.
  }
}

function isTyping(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.tagName === "TEXTAREA" || target.tagName === "INPUT" || target.isContentEditable)
  );
}

function open(url: string) {
  void openUrl(url).catch(() => undefined);
}

/** True if the body has no text of its own (comments and question blocks removed). */
function emptyBody(body: string): boolean {
  return bodyKind(body) !== "text";
}

type Finishing = TaskFinishing | null;

const NO_ITEMS: readonly ChecklistItem[] = [];

/** Ticks shown ahead of the snapshot, and the snapshot list they were made on. */
interface Local {
  readonly base: readonly ChecklistItem[];
  readonly items: readonly ChecklistItem[];
}

export function TaskCard({
  item,
  entry,
  me,
  onBack,
}: {
  readonly item: ItemRef;
  readonly entry: QuestionEntry;
  /** The account's login, named in the note's label. */
  readonly me?: string | undefined;
  readonly onBack: () => void;
}) {
  const now = useNow();
  const { markClosed } = useAnswered();
  const noteAnswered = useSheetAnswered();
  const target = useMemo<IssueTarget>(() => ({ ...item, kind: entry.kind }), [item, entry.kind]);
  const aiPrompt = useAiPrompt(target, entry, undefined);
  const copyAiPrompt = aiPrompt.copy;
  const checklistId = useId();
  const hintId = useId();
  const base = entry.checklist ?? NO_ITEMS;
  // Ticks shown before the forge confirms them. A newer snapshot (the next poll, another device)
  // wins once nothing is in flight.
  const [local, setLocal] = useState<Local | null>(null);
  const [pending, setPending] = useState<ReadonlySet<number>>(() => new Set());
  const items = local !== null && (local.base === base || pending.size > 0) ? local.items : base;
  const [itemError, setItemError] = useState<string | null>(null);
  const [closeToo, setCloseToo] = useState(loadCloseToo);
  const [finishing, setFinishing] = useState<Finishing>(null);
  const [error, setError] = useState<string | null>(null);
  // The note stays with its issue while the app runs; the card is mounted per issue.
  const [note, setNote] = useState(() => loadTaskNote(item));

  const tick = useCallback(
    async (row: ChecklistItem, checked: boolean) => {
      setItemError(null);
      setLocal({ base, items: withChecked(items, row.index, checked) });
      setPending((current) => new Set(current).add(row.index));
      try {
        const saved = await setTaskItem(target, row.index, row.text, checked);
        setLocal({ base, items: saved });
      } catch (err) {
        setLocal((current) =>
          current === null
            ? null
            : { base: current.base, items: withChecked(current.items, row.index, !checked) },
        );
        setItemError(t("tasks.itemFailed", { reason: errorText(err) }));
      } finally {
        setPending((current) => {
          const next = new Set(current);
          next.delete(row.index);
          return next;
        });
      }
    },
    [target, base, items],
  );

  const finish = useCallback(
    async (how: Exclude<Finishing, null>) => {
      if (finishing !== null) return;
      setFinishing(how);
      setError(null);
      try {
        const language = await forgeLang(item, entry.title, entry.body);
        await finishTask(
          target,
          taskComment(how, note, me, language),
          how === "done" ? { done: { close: closeToo } } : "hand_back",
        );
        saveTaskNote(item, "");
        // The core already dropped the task from the list and republished the counters.
        noteAnswered();
        markClosed(how === "done" ? "tasks.doneToast" : "tasks.handedBackToast");
        onBack();
      } catch (err) {
        setError(errorText(err));
        setFinishing(null);
      }
    },
    [finishing, target, item, entry, note, me, closeToo, noteAnswered, markClosed, onBack],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      const typing = isTyping(event.target);
      const id = matchShortcut(event, "detail", { mac: false, typing });
      if (id === null) return;
      if (id === "detail.back") {
        event.preventDefault();
        if (typing && isEditableTarget(event.target as HTMLElement))
          leaveField(event.target as HTMLElement);
        else onBack();
      } else if (id === "detail.open") {
        event.preventDefault();
        open(entry.url);
      } else if (id === "detail.copyPrompt") {
        event.preventDefault();
        void copyAiPrompt();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [onBack, entry.url, copyAiPrompt]);

  const singleKeys = useSingleKeys();
  const age = Math.max(0, now - Date.parse(entry.waiting_since));
  const { done, total } = progress(items);
  const left = total - done;
  const busy = finishing !== null;

  const toDo = taskToDo(entry);
  return (
    <div className="detail-view" data-kind="task" data-testid="detail-view">
      <div className="detail-view__scroll">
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
        </div>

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
            <Bar tone="waiting" step={age < HOUR ? 1 : age < 24 * HOUR ? 2 : 3} />
            <span className="detail-header__title-text" dir="auto">
              {entry.title}
            </span>
          </h2>
          {toDo !== null ? (
            <p className="task-todo" dir="auto" data-testid="task-todo">
              {t("tasks.toDo", { text: toDo })}
            </p>
          ) : (
            <p className="task-hint" data-testid="task-hint">
              {t("tasks.sectionHint")}
            </p>
          )}
        </header>

        {items.length > 0 && (
          <section
            className="task-checklist"
            aria-labelledby={checklistId}
            data-testid="task-checklist"
          >
            <h3 className="task-checklist__head" id={checklistId}>
              {t("tasks.checklist")}
              <span className="task-checklist__progress" data-testid="task-progress">
                {t("tasks.progress", { done, total })}
              </span>
            </h3>
            <ul className="task-checklist__items">
              {items.map((row) => (
                <li key={row.index} className="task-checklist__item">
                  <label className="task-check" data-testid={`task-item-${String(row.index)}`}>
                    <input
                      type="checkbox"
                      className="task-check__box"
                      checked={row.checked}
                      disabled={busy || pending.has(row.index)}
                      aria-busy={pending.has(row.index)}
                      onChange={(event) => {
                        void tick(row, event.target.checked);
                      }}
                      data-testid={`task-item-${String(row.index)}-box`}
                    />
                    <span className="task-check__text" dir="auto">
                      {row.text}
                    </span>
                  </label>
                </li>
              ))}
            </ul>
            {itemError !== null && <ErrorBar message={itemError} log testId="task-item-error" />}
          </section>
        )}

        {items.length === 0 && (
          <section className="detail-free" data-testid="task-description">
            <p className="detail-free__label">{t("tasks.description")}</p>
            {emptyBody(entry.body) ? (
              <p className="detail-context__empty">{t("detail.emptyBody")}</p>
            ) : (
              <Markdown text={entry.body} withoutQuestions testId="task-body" />
            )}
          </section>
        )}

        {/* Without a checklist the description above already is the whole body. */}
        {(items.length > 0 || entry.comments.length > 0) && (
          <details className="detail-context" data-testid="detail-context">
            <summary className="detail-context__summary" data-testid="detail-context-toggle">
              {t("detail.context")}
            </summary>
            <div className="detail-context__body">
              {items.length > 0 && (
                <>
                  <p className="detail-context__label">{t("detail.issueText")}</p>
                  {emptyBody(entry.body) ? (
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
                    {comment.author} ·{" "}
                    {formatAge(Math.max(0, now - Date.parse(comment.created_at)))}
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
        )}
      </div>

      <footer className="detail-footer task-footer" data-testid="task-footer">
        {error !== null && (
          <div className="task-footer__error">
            <ErrorBar
              message={error}
              actionLabel={t("detail.retry")}
              onAction={() => {
                setError(null);
              }}
              log
              testId="task-error"
            />
          </div>
        )}
        <div className="task-footer__note">
          <NoteField
            value={note}
            onChange={(text) => {
              setNote(text);
              saveTaskNote(item, text);
            }}
            onSubmit={() => {
              void finish("done");
            }}
            onSubmitAlt={() => {
              void finish("hand_back");
            }}
            disabled={busy}
            placeholder={t("tasks.notePlaceholder")}
            hint={t("tasks.noteKeys", { done: submitKeys(), back: submitKeys(true) })}
            testId="task-note"
          />
        </div>
        <p className="task-footer__hint" id={hintId} data-testid="task-left">
          {left > 0 ? tp("tasks.openLeft", left) : t("tasks.doneHint")}
        </p>
        <label className="detail-next task-footer__close" data-testid="task-close-too">
          <input
            type="checkbox"
            className="detail-next__box"
            checked={closeToo}
            disabled={busy}
            onChange={(event) => {
              setCloseToo(event.target.checked);
              saveCloseToo(event.target.checked);
            }}
            data-testid="task-close-too-toggle"
          />
          {t("tasks.closeToo")}
        </label>
        <div className="task-footer__buttons">
          <Button
            variant="secondary"
            busy={busy}
            aria-busy={finishing === "hand_back"}
            title={t("tasks.handBackHint")}
            onClick={() => {
              void finish("hand_back");
            }}
            data-testid="task-hand-back"
          >
            {finishing === "hand_back" ? t("tasks.sending") : t("tasks.handBack")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            aria-busy={finishing === "done"}
            aria-describedby={hintId}
            onClick={() => {
              void finish("done");
            }}
            data-testid="task-done"
          >
            {finishing === "done" ? t("tasks.sending") : t("tasks.done")}
          </Button>
        </div>
      </footer>
    </div>
  );
}
