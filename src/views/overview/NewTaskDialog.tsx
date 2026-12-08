// New task from the repository view (#569, #882, #923): one description field, formatted as you
// type (#1460), with files pasted, dropped or picked (#1459). The core writes a short title from
// it (the configured AI, else the first line), uploads the files, links them in the issue and
// marks it ready (#1461), so the autopilot takes it into the queue. Type, priority (#1635) and
// release stand below the description without a fold and without a title field (#2045), the
// next release chosen (#1825); what was typed survives closing the dialog. Without a chosen priority
// the dispatcher puts a bug before others. "Report a bug" (#1852) opens the same dialog on its
// bug form (`BugFields`): the description becomes "What happened?", and the switch "Task | Bug"
// changes the form without losing anything typed. A picture can be marked up before it goes, and
// on macOS "Screenshot" captures one straight into the editor (#1857).

import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  assignRelease,
  createTask,
  sortBugReport,
  type CreatedTask,
  type SortedBugReport,
  type TaskKind,
} from "../../core/api";
import type { ForgeKind, PlannedRelease } from "../../core/types";
import { formatAge, t } from "../../i18n";
import { useNow } from "../../state/sync";
import { Button } from "../../ui/Button";
import { AnnotateDialog, type Annotated } from "../../ui/annotate/AnnotateDialog";
import {
  captureName,
  captureScreenshot,
  fromBase64,
  useCaptureSupported,
} from "../../ui/annotate/capture";
import { editedName } from "../../ui/annotate/model";
import { ErrorBar } from "../../ui/ErrorBar";
import { FileChipAction, FileChips } from "../../ui/files/FileChips";
import { Icon } from "../../ui/Icon";
import { MarkdownEditor, type MarkdownEditorApi } from "../../ui/MarkdownEditor";
import { useFocusRescue } from "../../ui/focusRescue";
import { useFileIntake } from "../../ui/files/useFileIntake";
import { showModalWithOpener } from "../../ui/modalDialog";
import { releaseChoices, taskChoice } from "../dashboard/releaseEdit";
import { PromptButton } from "../prompts/PromptButton";
import { BugFields } from "./BugFields";
import { BugReview } from "./BugReview";
import { IdeaInterview } from "./IdeaInterview";
import { carryFiles, linkFiles } from "./interviewFiles";
import { applyInterview } from "./interviewModel";
import {
  clearInterview,
  loadInterview,
  pausedCount,
  saveInterview,
  type PausedInterview,
} from "./interviewPause";
import { usePausedInterview } from "./usePausedInterview";
import {
  applySorted,
  linkProblem,
  severityPriority,
  type BugDraft,
  type TaskMode,
} from "./bugReport";
import {
  EMPTY_DRAFT,
  clearDraft,
  loadDraft,
  saveDraft,
  taskRequest,
  type TaskDraft,
} from "./taskDraft";
import {
  ACCEPT,
  LINK_SCHEME,
  attachmentSupport,
  createFailure,
  fileReference,
  isImage,
  newFileId,
  previewUrl,
  refusal,
  refusalText,
  takeFiles,
  uniqueName,
  withoutReference,
  type TaskFile,
} from "./taskFiles";
import { fromFile, type IncomingFile } from "./taskDrop";
import "../dashboard/LabelDialog.css";
import "./NewTaskDialog.css";

export interface NewTaskTarget {
  readonly account: string;
  readonly repo: string;
  /** The account's forge; GitHub takes no files. */
  readonly forge?: ForgeKind | undefined;
  /** The repo's open releases when release planning is on, else `null`. */
  readonly releases?: readonly PlannedRelease[] | null;
}

const ID = "repo-task-new";
const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const MOD = MAC ? "⌘" : "Ctrl+";
const KINDS = [
  ["bug", "newTask.typeBug"],
  ["feature", "newTask.typeFeature"],
  ["chore", "newTask.typeChore"],
] as const satisfies readonly (readonly [TaskKind, string])[];
const PRIORITIES = [
  "newTask.priority0",
  "newTask.priority1",
  "newTask.priority2",
  "newTask.priority3",
] as const;

/** A problem the dialog shows: a refused file, a failed create, a failed release. */
type Problem =
  | { readonly kind: "files"; readonly lines: readonly string[] }
  | { readonly kind: "create"; readonly text: string }
  | { readonly kind: "release"; readonly created: CreatedTask };

const MODES = [
  ["task", "bugReport.modeTask"],
  ["bug", "bugReport.modeBug"],
] as const satisfies readonly (readonly [TaskMode, string])[];

/** What "Sort with AI" brought: a suggestion to review, or nothing usable. */
type Sorting =
  | { readonly kind: "busy" }
  | { readonly kind: "found"; readonly sorted: SortedBugReport }
  | { readonly kind: "failed" };

/**
 * Creates once; `onDone` gets the new issue (number, title, address) and closes the dialog. `mode`
 * is the form it opens on ("Report a bug": `bug`); without it a draft keeps its own.
 */
/** A picture open in the annotation editor: a held file, or a capture not attached yet. */
interface Marking {
  readonly file: TaskFile | null;
  readonly name: string;
  readonly data: string;
  readonly source: string;
}

/** Images the editor can open; a GIF may move, marking it would freeze it. */
function markable(file: TaskFile): boolean {
  return file.preview !== null && file.kind !== "gif";
}

/** Creates once; `onDone` gets the new issue (number, title, address) and closes the dialog. */
export function NewTaskDialog({
  target,
  mode: openOn,
  seed,
  interview: toInterview = false,
  onDone,
  onClose,
}: {
  readonly target: NewTaskTarget;
  readonly mode?: TaskMode | undefined;
  /**
   * A description to start with (a task from an inquiry, #2368): the stored draft stays as it is,
   * neither restored nor overwritten.
   */
  readonly seed?: string | undefined;
  /** Opens straight into the repository's paused idea interview, when there is one (#2062). */
  readonly interview?: boolean | undefined;
  readonly onDone: (created: CreatedTask) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const editor = useRef<MarkdownEditorApi | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const ids = useId();
  const stored = seed === undefined;
  const [restored] = useState<TaskDraft | null>(() =>
    stored ? loadDraft(target.account, target.repo) : null,
  );
  const [draft, setDraft] = useState<TaskDraft>(() => {
    const start = restored ?? (seed === undefined ? EMPTY_DRAFT : { ...EMPTY_DRAFT, body: seed });
    // The interview belongs to the task form.
    if (toInterview) return { ...start, mode: "task" };
    return openOn === undefined ? start : { ...start, mode: openOn };
  });
  const bugMode = draft.mode === "bug";
  const [sorting, setSorting] = useState<Sorting | null>(null);
  const [showRestored, setShowRestored] = useState(restored !== null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const support = attachmentSupport(target.forge);
  const canCapture = useCaptureSupported();
  const [capturing, setCapturing] = useState(false);
  const [marking, setMarking] = useState<Marking | null>(null);
  // The interview (#2062) works on the description as it stood when it opened; a paused one
  // (kept per repository) goes on where it was left.
  const [interview, setInterview] = useState<{ readonly paused: PausedInterview | null } | null>(
    () => {
      if (!toInterview) return null;
      const paused = loadInterview(target.account, target.repo);
      return paused === null ? null : { paused };
    },
  );
  const interviewing = interview !== null;
  const waiting = usePausedInterview(target.account, target.repo);
  const [restarting, setRestarting] = useState(false);
  const openInterview = (fresh: boolean) => {
    if (fresh) clearInterview(target.account, target.repo);
    setRestarting(false);
    setInterview({ paused: fresh ? null : loadInterview(target.account, target.repo) });
  };
  const releases = target.releases ?? null;
  const options = useMemo(() => (releases === null ? [] : releaseChoices(releases)), [releases]);
  // The draft's release as offered now; a new draft holds `next`, the next release (#1825).
  const release = taskChoice(options, draft.release);
  // The newest draft, for the close handler and the file reader that finish later.
  const current = useRef(draft);
  useLayoutEffect(() => {
    current.current = draft;
  }, [draft]);
  const created = useRef(false);
  // The pressed button is disabled while sending, which drops the focus to the page (#1158): after
  // a failure the kept text takes it, to fix or send again.
  const rescueFocus = useFocusRescue(
    busy,
    () => document.getElementById(`${ids}-body-editor`) ?? document.getElementById(`${ids}-body`),
  );

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  // Whatever is left when the dialog goes is the draft; a created task leaves none.
  useEffect(
    () => () => {
      if (!created.current && stored) saveDraft(target.account, target.repo, current.current);
    },
    [target.account, target.repo, stored],
  );

  const update = (change: Partial<TaskDraft>) => {
    setDraft((d) => ({ ...d, ...change }));
  };
  const updateBug = (change: Partial<BugDraft>) => {
    setDraft((d) => ({ ...d, bug: { ...d.bug, ...change } }));
  };

  // "Sort with AI" (#1852): the text in "What happened?" goes to the AI; what comes back is shown
  // for review and taken over only on "Take over".
  const sortRun = useRef(0);
  const sort = () => {
    const text = current.current.body.trim();
    if (text === "" || busy || sorting?.kind === "busy") return;
    const run = ++sortRun.current;
    setSorting({ kind: "busy" });
    sortBugReport(text).then(
      (sorted) => {
        if (run !== sortRun.current) return;
        setSorting(sorted === null ? { kind: "failed" } : { kind: "found", sorted });
      },
      () => {
        if (run === sortRun.current) setSorting({ kind: "failed" });
      },
    );
  };
  useEffect(
    () => () => {
      sortRun.current += 1;
    },
    [],
  );

  const images = useMemo(() => {
    const out: Record<string, string> = {};
    for (const f of draft.files) if (f.preview !== null) out[f.id] = f.preview;
    return out;
  }, [draft.files]);

  const valid = draft.body.trim() !== "" && !(bugMode && linkProblem(draft.bug));
  const retrying = draft.resume !== null;

  // Every way in (picker, paste, drop) ends here, so the limits and messages are the same.
  const addIncoming = (files: readonly IncomingFile[]) => {
    if (files.length === 0 || busy) return;
    setShowRestored(false);
    if (support === "none") {
      setProblem({
        kind: "files",
        lines: [t("newTask.attachNone", { forge: t("settings.forgeGithub") })],
      });
      return;
    }
    const { taken, refused } = takeFiles(files, current.current.files, new Date());
    const lines = refused.map(({ name, reason }) =>
      t("newTask.fileProblem", { name: name || "?", problem: t(refusalText(reason)) }),
    );
    setProblem(lines.length > 0 ? { kind: "files", lines } : null);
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
          setDraft((d) => ({ ...d, files: [...d.files, entry] }));
          editor.current?.insertBlock(fileReference(entry));
        },
        () => {
          setProblem({
            kind: "files",
            lines: [t("newTask.fileProblem", { name, problem: t("newTask.fileUnreadable") })],
          });
        },
      );
    }
  };

  const addFiles = (files: readonly File[]) => {
    addIncoming(files.map(fromFile));
  };

  // Images pasted anywhere in the dialog become attachments (#1674), not only with the caret in
  // the description: the dialog may open with the focus on the page (a click in WebKit), on
  // "Attach file" after the file picker, or in a select. The editor takes its own pastes first.
  // Without a text field, Cmd/Ctrl+V gives the description the focus first, so the paste (text or
  // image) lands there. The interview sheet takes its own pastes and drops while open (#2062).
  const { dragging, setDragging, dropProps } = useFileIntake({
    target: dialog,
    takes: () => support !== "none" && !busy && marking === null && !interviewing,
    onFiles: addIncoming,
    pasteField: () => editor.current?.focus(),
  });

  const removeFile = (file: TaskFile) => {
    setDraft((d) => ({
      ...d,
      files: d.files.filter((f) => f.id !== file.id),
      body: withoutReference(d.body, file.id),
    }));
    editor.current?.focus();
  };

  const capture = () => {
    if (busy || capturing) return;
    setCapturing(true);
    setShowRestored(false);
    void captureScreenshot().then((result) => {
      setCapturing(false);
      if (result.kind === "ok") {
        setProblem(null);
        setMarking({
          file: null,
          name: captureName(new Date()),
          data: result.data,
          source: `data:image/png;base64,${result.data}`,
        });
      } else if (result.kind === "failed") {
        setProblem({ kind: "files", lines: [t("annotate.captureFailed")] });
      }
    });
  };

  // A capture is attached as it comes back from the editor; a held picture is replaced in place,
  // so the description's link to it stays.
  const applyMarking = (result: Annotated | null) => {
    const open = marking;
    setMarking(null);
    if (open === null) return;
    const held = open.file;
    if (held === null) {
      const data = result?.data ?? open.data;
      addFiles([new File([fromBase64(data)], open.name, { type: "image/png" })]);
      return;
    }
    if (result === null) return;
    const others = current.current.files.filter((f) => f.id !== held.id);
    const name = uniqueName(editedName(held.name), new Set(others.map((f) => f.name)));
    const reason = refusal("png", result.size, others);
    if (reason !== null) {
      setProblem({
        kind: "files",
        lines: [t("newTask.fileProblem", { name, problem: t(refusalText(reason)) })],
      });
      return;
    }
    setProblem(null);
    setDraft((d) => ({
      ...d,
      files: d.files.map((f) =>
        f.id === held.id
          ? {
              ...f,
              name,
              kind: "png",
              size: result.size,
              data: result.data,
              preview: previewUrl("png", result.data),
            }
          : f,
      ),
    }));
  };

  const finish = (task: CreatedTask) => {
    created.current = true;
    if (stored) clearDraft(target.account, target.repo);
    onDone(task);
  };

  const save = () => {
    if (busy || !valid) return;
    if (problem?.kind === "release") {
      finish(problem.created);
      return;
    }
    setBusy(true);
    setProblem(null);
    setShowRestored(false);
    const d = current.current;
    const request = taskRequest(d, options);
    createTask(target.account, target.repo, d.body, request.extras).then(
      (task) => {
        if (request.release === null) {
          finish(task);
          return;
        }
        assignRelease(target.account, target.repo, [task.number], request.release).then(
          () => {
            finish(task);
          },
          () => {
            // The task is there; only the release is missing. Nothing to create again.
            created.current = true;
            if (stored) clearDraft(target.account, target.repo);
            setBusy(false);
            setProblem({ kind: "release", created: task });
          },
        );
      },
      (err: unknown) => {
        const failure = createFailure(err);
        const cause =
          failure.file === null
            ? t(failure.text)
            : t("newTask.fileProblem", { name: failure.file, problem: t(failure.text) });
        const resume = failure.issue ?? d.resume;
        setDraft((now) => ({ ...now, resume }));
        rescueFocus();
        setBusy(false);
        setProblem({
          kind: "create",
          text: resume === null ? cause : t("newTask.partial", { number: resume, problem: cause }),
        });
      },
    );
  };

  const close = () => {
    if (busy) return;
    // The task exists already; closing goes to it like the button does.
    if (problem?.kind === "release") finish(problem.created);
    else onClose();
  };

  const referenced = (file: TaskFile) => draft.body.includes(`](${LINK_SCHEME}${file.id})`);

  return (
    <dialog
      ref={dialog}
      className={`label-dialog task-dialog${bugMode ? " task-dialog--bug" : ""}`}
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      {...dropProps}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        // Handled here, so the shell does not also leave the view.
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
      data-testid={`${ID}-dialog`}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {bugMode
            ? t("bugReport.dialogTitle", { repo: target.repo })
            : t("board.newIssueTitle", { repo: target.repo })}
        </h2>
        {/* Task or bug (#1852): one text, so switching keeps it; native radios keep the arrows. */}
        <fieldset className="task-dialog__modes" data-testid={`${ID}-modes`}>
          <legend className="visually-hidden">{t("bugReport.mode")}</legend>
          {MODES.map(([mode, text]) => (
            <label key={mode} className="task-dialog__mode">
              <input
                className="visually-hidden"
                type="radio"
                name={`${ids}-mode`}
                checked={draft.mode === mode}
                data-testid={`${ID}-mode-${mode}`}
                disabled={busy}
                onChange={() => {
                  update({ mode });
                }}
              />
              {mode === "bug" && <Icon name="bug" />}
              {t(text)}
            </label>
          ))}
        </fieldset>
        {showRestored && (
          <p className="task-dialog__restored" data-testid={`${ID}-restored`}>
            <span>{t("newTask.draftRestored")}</span>
            <button
              type="button"
              className="task-dialog__link"
              onClick={() => {
                // The form stays the one open; only what was typed goes.
                setDraft({ ...EMPTY_DRAFT, mode: draft.mode });
                setSorting(null);
                if (stored) clearDraft(target.account, target.repo);
                setShowRestored(false);
                setProblem(null);
                editor.current?.focus();
              }}
              data-testid={`${ID}-discard`}
            >
              {t("newTask.draftDiscard")}
            </button>
          </p>
        )}
        {!bugMode && !interviewing && waiting !== null && (
          <PausedNote
            paused={waiting}
            restarting={restarting}
            disabled={busy}
            onResume={() => {
              openInterview(false);
            }}
            onRestart={() => {
              setRestarting(true);
            }}
            onRestartConfirmed={() => {
              openInterview(true);
            }}
            onBack={() => {
              setRestarting(false);
            }}
          />
        )}
        <div className="task-dialog__body-head">
          <label className="label-dialog__field" id={`${ids}-label`} htmlFor={`${ids}-body`}>
            {bugMode ? t("bugReport.happened") : t("board.newIssueBody")}
          </label>
          {bugMode && (
            <button
              type="button"
              className="task-dialog__link task-dialog__sort"
              disabled={busy || sorting?.kind === "busy" || draft.body.trim() === ""}
              title={t("bugReport.sortHint")}
              aria-describedby={`${ids}-sort-hint`}
              onClick={sort}
              data-testid={`${ID}-sort`}
            >
              {sorting?.kind === "busy" ? t("bugReport.sortBusy") : t("bugReport.sort")}
            </button>
          )}
          {!bugMode && (
            <Button
              variant="secondary"
              className="task-dialog__prompts"
              aria-haspopup="dialog"
              title={t("interview.buttonHint")}
              disabled={busy}
              onClick={() => {
                openInterview(false);
              }}
              data-testid={`${ID}-interview`}
            >
              <Icon name="chat" />
              {t("interview.button")}
            </Button>
          )}
          <PromptButton
            target="task"
            className="task-dialog__prompts"
            disabled={busy}
            onInsert={(text) => {
              editor.current?.insertBlock(text);
              editor.current?.focus();
            }}
            testId={`${ID}-prompts`}
          />
        </div>
        {bugMode && (
          <p className="visually-hidden" id={`${ids}-sort-hint`}>
            {t("bugReport.sortHint")}
          </p>
        )}
        <div className={`task-dialog__drop${dragging ? " task-dialog__drop--active" : ""}`}>
          <MarkdownEditor
            id={`${ids}-body`}
            labelledBy={`${ids}-label`}
            describedBy={`${ids}-hint ${ids}-format`}
            {...(bugMode ? { placeholder: t("bugReport.happenedExample") } : {})}
            value={draft.body}
            images={images}
            disabled={busy}
            autoFocus
            onChange={(body) => {
              update({ body });
            }}
            onSubmit={save}
            onFiles={(files) => {
              setDragging(false);
              addFiles(files);
            }}
            testId={`${ID}-body`}
            apiRef={editor}
          />
          {dragging && (
            <div
              className="task-dialog__drop-note"
              aria-hidden="true"
              data-testid={`${ID}-drop-note`}
            >
              {t("newTask.dropHere")}
            </div>
          )}
        </div>
        <p className="visually-hidden" id={`${ids}-format`}>
          {t("newTask.editorHint", { mod: MOD })}
        </p>
        {bugMode && sorting !== null && sorting.kind !== "busy" && (
          <BugReview
            sorted={sorting.kind === "found" ? sorting.sorted : null}
            disabled={busy}
            onApply={(sorted) => {
              setDraft((d) => {
                const next = applySorted(d.body, d.bug, d.priority, sorted);
                return { ...d, body: next.body, bug: next.bug, priority: next.priority };
              });
              setSorting(null);
              editor.current?.focus();
            }}
            onDiscard={() => {
              setSorting(null);
              editor.current?.focus();
            }}
          />
        )}
        {bugMode && (
          <BugFields
            ids={ids}
            bug={draft.bug}
            disabled={busy}
            onChange={updateBug}
            onSeverity={(severity) => {
              setDraft((d) => ({
                ...d,
                bug: { ...d.bug, severity },
                priority: severityPriority(severity),
              }));
            }}
          />
        )}
        <FileChips
          files={draft.files}
          label={t("newTask.files")}
          disabled={busy}
          onRemove={removeFile}
          actions={(file) => (
            <>
              {markable(file) && (
                <FileChipAction
                  label={t("annotate.edit", { name: file.name })}
                  icon="pencil"
                  disabled={busy}
                  onClick={() => {
                    setMarking({
                      file,
                      name: file.name,
                      data: file.data,
                      source: file.preview ?? "",
                    });
                  }}
                  testId={`${ID}-file-mark`}
                />
              )}
              {!referenced(file) && (
                <FileChipAction
                  label={t("newTask.fileInsert", { name: file.name })}
                  icon={isImage(file.kind) ? "plus" : "link"}
                  disabled={busy}
                  onClick={() => {
                    editor.current?.insertBlock(fileReference(file));
                  }}
                  testId={`${ID}-file-insert`}
                />
              )}
            </>
          )}
          testId={ID}
        />
        <div className="task-dialog__tools">
          {support === "none" ? (
            <p className="task-dialog__note" data-testid={`${ID}-no-files`}>
              {t("newTask.attachNone", { forge: t("settings.forgeGithub") })}
            </p>
          ) : (
            <>
              <span className="task-dialog__attach">
                <Button
                  variant="secondary"
                  busy={busy}
                  title={t("newTask.attachHint", { mod: MOD })}
                  aria-describedby={`${ids}-attach`}
                  onClick={() => picker.current?.click()}
                  data-testid={`${ID}-attach`}
                >
                  <Icon name="paperclip" />
                  {t("newTask.attach")}
                </Button>
                {canCapture && (
                  <Button
                    variant="secondary"
                    busy={busy}
                    disabled={capturing}
                    title={t("annotate.captureHint")}
                    aria-describedby={`${ids}-capture`}
                    onClick={capture}
                    data-testid={`${ID}-capture`}
                  >
                    <Icon name="camera" />
                    {t("annotate.capture")}
                  </Button>
                )}
                {/* Pasting is the quickest way to add a screenshot; say so where the files go (#1658). */}
                <span
                  className="task-dialog__paste"
                  aria-hidden="true"
                  data-testid={`${ID}-paste-hint`}
                >
                  {t("newTask.pasteHint", { mod: MOD })}
                </span>
              </span>
              <span className="visually-hidden" id={`${ids}-attach`}>
                {t("newTask.attachHint", { mod: MOD })}
              </span>
              {canCapture && (
                <span className="visually-hidden" id={`${ids}-capture`}>
                  {t("annotate.captureHint")}
                </span>
              )}
              <input
                ref={picker}
                type="file"
                multiple
                accept={ACCEPT}
                hidden
                onChange={(event) => {
                  addFiles([...(event.target.files ?? [])]);
                  event.target.value = "";
                }}
                data-testid={`${ID}-picker`}
              />
            </>
          )}
        </div>
        <div className="task-dialog__extras" data-testid={`${ID}-extras`}>
          <div className="task-dialog__pair">
            <div className="task-dialog__pair-field" hidden={bugMode}>
              <label className="label-dialog__field" htmlFor={`${ids}-kind`}>
                {t("newTask.typeLabel")}
              </label>
              <select
                id={`${ids}-kind`}
                className="input"
                value={draft.kind ?? ""}
                disabled={busy}
                onChange={(event) => {
                  update({
                    kind: KINDS.find(([k]) => k === event.target.value)?.[0] ?? null,
                  });
                }}
                data-testid={`${ID}-kind`}
              >
                <option value="">{t("newTask.typeNone")}</option>
                {KINDS.map(([kind, text]) => (
                  <option key={kind} value={kind}>
                    {t(text)}
                  </option>
                ))}
              </select>
            </div>
            <div className="task-dialog__pair-field">
              <label className="label-dialog__field" htmlFor={`${ids}-priority`}>
                {t("newTask.priorityLabel")}
              </label>
              <select
                id={`${ids}-priority`}
                className="input"
                value={draft.priority === null ? "" : String(draft.priority)}
                disabled={busy}
                aria-describedby={bugMode ? `${ids}-severity-hint` : `${ids}-priority-hint`}
                onChange={(event) => {
                  const value = event.target.value;
                  update({ priority: value === "" ? null : Number(value) });
                }}
                data-testid={`${ID}-priority`}
              >
                <option value="">{t("newTask.priorityAuto")}</option>
                {PRIORITIES.map((text, p) => (
                  <option key={text} value={String(p)}>
                    {t(text)}
                  </option>
                ))}
              </select>
            </div>
          </div>
          {/* A bug's priority is explained beside "How bad?" already (#2045). */}
          {!bugMode && (
            <p className="label-dialog__hint" id={`${ids}-priority-hint`}>
              {t("newTask.priorityHint")}
            </p>
          )}
          {options.length > 0 && (
            <>
              <label className="label-dialog__field" htmlFor={`${ids}-release`}>
                {t("newTask.releaseLabel")}
              </label>
              <select
                id={`${ids}-release`}
                className="input"
                value={release}
                disabled={busy}
                onChange={(event) => {
                  update({ release: event.target.value });
                }}
                data-testid={`${ID}-release`}
              >
                {options.map((o) => (
                  <option key={o.key} value={o.key}>
                    {o.title ??
                      t(o.key === "none" ? "releasePlan.moveNone" : "releasePlan.moveNext")}
                  </option>
                ))}
              </select>
            </>
          )}
        </div>
        <p className="label-dialog__hint" id={`${ids}-hint`} data-testid={`${ID}-hint`}>
          {t("board.newIssueReadyHint")}
        </p>
        {problem?.kind === "files" && (
          <ErrorBar message={problem.lines.join(" ")} testId={`${ID}-file-error`} />
        )}
        {problem?.kind === "create" && <ErrorBar message={problem.text} testId={`${ID}-error`} />}
        {problem?.kind === "release" && (
          <ErrorBar
            message={t("newTask.releaseFailed", { number: problem.created.number })}
            testId={`${ID}-release-error`}
          />
        )}
        <p className="visually-hidden" role="status">
          {busy ? t("board.newIssueBusy") : ""}
        </p>
        <div className="label-dialog__actions">
          {problem?.kind !== "release" && (
            <Button variant="secondary" busy={busy} onClick={close} data-testid={`${ID}-cancel`}>
              {t("dashboard.labelsCancel")}
            </Button>
          )}
          <Button
            variant="primary"
            type="submit"
            busy={busy}
            disabled={!valid}
            data-testid={`${ID}-submit`}
          >
            {busy
              ? t("board.newIssueBusy")
              : problem?.kind === "release"
                ? t("newTask.releaseDone")
                : retrying
                  ? t("newTask.retry")
                  : bugMode
                    ? t("bugReport.submit")
                    : t("board.newIssueSubmit")}
          </Button>
        </div>
      </form>
      {interview !== null && (
        <div className="dialog-layer">
          <IdeaInterview
            repo={target.repo}
            idea={draft.body}
            paused={interview.paused}
            onChange={(paused, worth) => {
              if (worth) saveInterview(target.account, target.repo, paused);
              else clearInterview(target.account, target.repo);
            }}
            onDiscard={() => {
              clearInterview(target.account, target.repo);
              setInterview(null);
            }}
            onApply={(description, idea, files) => {
              clearInterview(target.account, target.repo);
              setInterview(null);
              // The interview's files join the task's files by the task's own rules, and the
              // description links them; they go up with the task like any other attachment.
              const carried =
                support === "none" || files.length === 0
                  ? { taken: [], refused: [] }
                  : carryFiles(files, current.current.files, new Date());
              setDraft((d) => ({
                ...d,
                body: linkFiles(applyInterview(d.body, idea, description), carried.taken),
                files: [...d.files, ...carried.taken],
              }));
              const lines = carried.refused.map(({ name, reason }) =>
                t("newTask.fileProblem", { name, problem: t(refusalText(reason)) }),
              );
              if (support === "none" && files.length > 0) {
                lines.unshift(t("interview.filesStay", { forge: t("settings.forgeGithub") }));
              }
              setProblem(lines.length > 0 ? { kind: "files", lines } : null);
              editor.current?.focus();
            }}
            onClose={() => {
              setInterview(null);
            }}
            testId={`${ID}-interview-dialog`}
          />
        </div>
      )}
      {marking !== null && (
        <AnnotateDialog
          source={marking.source}
          name={marking.name}
          onApply={applyMarking}
          onCancel={() => {
            setMarking(null);
          }}
          testId={`${ID}-annotate`}
        />
      )}
    </dialog>
  );
}

/** A paused idea interview of this repository (#2062): continue it, or discard it and start over. */
function PausedNote({
  paused,
  restarting,
  disabled,
  onResume,
  onRestart,
  onRestartConfirmed,
  onBack,
}: {
  readonly paused: PausedInterview;
  readonly restarting: boolean;
  readonly disabled: boolean;
  readonly onResume: () => void;
  readonly onRestart: () => void;
  readonly onRestartConfirmed: () => void;
  readonly onBack: () => void;
}) {
  const now = useNow();
  const ago = formatAge(Math.max(0, now - paused.pausedAt));
  const count = pausedCount(paused.sheet);
  const rounds = paused.sheet.rounds;
  const text =
    rounds === 0
      ? t("interview.pausedNoteStart", { ago })
      : t("interview.pausedNote", {
          ago,
          progress: t(count === 1 ? "interview.progressOne" : "interview.progress", {
            round: String(rounds),
            count: String(count),
          }),
        });
  return (
    <div className="task-dialog__paused" role="group" data-testid={`${ID}-paused`}>
      <p className="task-dialog__paused-text">
        <Icon name="chat" />
        <span>{restarting ? t("interview.restartConfirm") : text}</span>
      </p>
      <div className="task-dialog__paused-actions">
        {restarting ? (
          <>
            <Button variant="secondary" onClick={onBack} data-testid={`${ID}-paused-back`}>
              {t("interview.confirmBack")}
            </Button>
            <Button
              variant="secondary"
              onClick={onRestartConfirmed}
              data-testid={`${ID}-paused-restart-confirm`}
            >
              {t("interview.restartConfirmButton")}
            </Button>
          </>
        ) : (
          <>
            <Button
              variant="secondary"
              disabled={disabled}
              onClick={onRestart}
              data-testid={`${ID}-paused-restart`}
            >
              {t("interview.restart")}
            </Button>
            <Button
              variant="primary"
              disabled={disabled}
              onClick={onResume}
              data-testid={`${ID}-paused-resume`}
            >
              {t("interview.resume")}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}
