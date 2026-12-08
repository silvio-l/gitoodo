// The interview of a new task (#2062): the AI asks about a product or feature idea in short
// rounds, checks it for gaps and contradictions and writes a description an agent can work from.
// The person decides when it ends: a description the AI writes on its own comes with "Go deeper"
// and "Add something", and every 15 questions the sheet asks whether to go on instead of ending.
// Images and small text files go in by button, drop or paste; the AI reads them along, and on
// "Apply" they join the task's files. The person reads and changes the description before it goes
// into the task's description field; nothing is sent to the forge from here.

import { useEffect, useId, useLayoutEffect, useReducer, useRef, useState } from "react";
import type { DragEvent } from "react";
import {
  droppedFileRead,
  droppedFiles,
  dispatcherStatus,
  ideaInterviewCancel,
  ideaInterviewRound,
  subscribe,
  type InterviewQuestion,
  type InterviewScope,
  type InterviewTurn,
} from "../../core/api";
import type { AgentKind } from "../../core/types";
import { AGENT_NAME } from "../../core/aiModels";
import { formatBytes, formatList, t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { FileChips } from "../../ui/files/FileChips";
import { Icon } from "../../ui/Icon";
import { filesOf, isPasteKey, isTextEntry, taken } from "../../ui/markdown/pastedFiles";
import { showLayerWithOpener } from "../../ui/modalDialog";
import { InterviewStatus } from "./InterviewStatus";
import { NO_STEPS, addStep, type RoundSteps } from "./interviewSteps";
import {
  INTERVIEW_ACCEPT,
  INTERVIEW_MAX_FILES,
  INTERVIEW_MAX_IMAGE_BYTES,
  INTERVIEW_MAX_TEXT_BYTES,
  INTERVIEW_MAX_TOTAL_BYTES,
  interviewRefusalText,
  roundFiles,
  takeInterviewFiles,
} from "./interviewFiles";
import {
  CHECK_QUESTIONS,
  MAX_QUESTIONS,
  START,
  afterAnswers,
  asked,
  canGoDeeper,
  sheetStep,
  startAnswer,
  withAddition,
  type InterviewAnswer,
  type Stopped,
} from "./interviewModel";
import {
  leaving,
  resumeRound,
  worthKeeping,
  type Leave,
  type PausedInterview,
} from "./interviewPause";
import { newFileId, previewUrl, type TaskFile } from "./taskFiles";
import {
  carriesFiles,
  fromDropped,
  fromFile,
  shellDrag,
  shellScale,
  type IncomingFile,
  type ShellDrag,
} from "./taskDrop";
import "../dashboard/LabelDialog.css";
import "./NewTaskDialog.css";
import "./IdeaInterview.css";

const SCOPES: readonly (readonly [InterviewScope, MessageKey, MessageKey])[] = [
  ["feature", "interview.scopeFeature", "interview.scopeFeatureHint"],
  ["product", "interview.scopeProduct", "interview.scopeProductHint"],
];

const STOPPED: Readonly<Record<Stopped, MessageKey>> = {
  ai: "interview.stoppedAi",
  person: "interview.stoppedPerson",
  limit: "interview.stoppedLimit",
};

const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const MOD = MAC ? "⌘" : "Ctrl+";

let roundSequence = 0;

export function IdeaInterview({
  repo,
  idea: initialIdea,
  paused = null,
  onApply,
  onChange,
  onClose,
  onDiscard,
  testId,
}: {
  readonly repo: string;
  /** What the description field held when the interview opened. */
  readonly idea: string;
  /** A paused interview to continue where it was left; a running round is sent again. */
  readonly paused?: PausedInterview | null;
  /** "Apply": the description, the idea it started from and the attached files. */
  readonly onApply: (description: string, idea: string, files: readonly TaskFile[]) => void;
  /** Every change, to keep: `worth` is false while there is nothing to keep yet. */
  readonly onChange: (paused: PausedInterview, worth: boolean) => void;
  /** The sheet closes and the interview stays kept ("Continue later", Escape, the window). */
  readonly onClose: () => void;
  /** The person discarded the interview (after the question) or there was nothing to keep. */
  readonly onDiscard: () => void;
  readonly testId: string;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const ids = useId();
  const [scope, setScope] = useState<InterviewScope>(paused?.scope ?? "feature");
  const [idea, setIdea] = useState(paused?.idea ?? initialIdea.trim());
  const [sheet, dispatch] = useReducer(sheetStep, paused?.sheet ?? START);
  const [files, setFiles] = useState<readonly TaskFile[]>(paused?.files ?? []);
  // Files a restart could not keep (images): named on resume until the next round goes out.
  const [lost, setLost] = useState<readonly string[]>(paused?.lost ?? []);
  // "Cancel" asks once before the work goes (#2062).
  const [confirming, setConfirming] = useState(false);
  const [problem, setProblem] = useState<readonly string[]>([]);
  const [dragging, setDragging] = useState(false);
  const phase = sheet.phase;
  const busy = phase.kind === "busy";
  // A round that comes back after the dialog closed or a newer round began is dropped.
  const run = useRef(0);
  const pending = useRef<number | null>(null);
  const [alternatives, setAlternatives] = useState<AgentKind[]>([]);
  // The running round's live steps and when it began; steps of an older round are dropped.
  const [steps, setSteps] = useState<RoundSteps>(NO_STEPS);
  const [attemptError, setAttemptError] = useState("");
  const [since, setSince] = useState(0);
  useEffect(
    () =>
      subscribe("interview-progress", ({ round, step }) => {
        if (round === run.current) setSteps((now) => addStep(now, step));
      }),
    [],
  );
  const modelWait = steps.current?.kind === "model_wait" || steps.current?.kind === "model_active";
  const activeAgent = steps.current?.detail;
  useEffect(() => {
    if (!busy || !modelWait) return;
    let live = true;
    const timer = window.setTimeout(
      () => {
        void dispatcherStatus()
          .then(({ status }) => {
            if (live)
              setAlternatives(
                (status?.providers ?? [])
                  .filter(
                    (p) =>
                      p.agent !== activeAgent &&
                      p.ready &&
                      !p.blocked &&
                      !p.wait &&
                      (!p.locked_until || p.locked_until * 1000 <= Date.now()),
                  )
                  .map((p) => p.agent),
              );
          })
          .catch(() => undefined);
      },
      Math.max(0, since + 20000 - Date.now()),
    );
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [busy, modelWait, since, activeAgent]);
  // The newest files, for readers that finish later.
  const held = useRef(files);
  useLayoutEffect(() => {
    held.current = files;
  }, [files]);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const restore = showLayerWithOpener(node);
    return () => {
      if (pending.current !== null)
        void ideaInterviewCancel(pending.current).catch(() => undefined);
      pending.current = null;
      run.current += 1;
      restore();
    };
  }, []);

  // Every change is kept at once, so closing in any way (or the app quitting) loses nothing.
  const changed = useRef(onChange);
  useLayoutEffect(() => {
    changed.current = onChange;
  });
  useEffect(() => {
    const now: PausedInterview = { scope, idea, sheet, files, lost, pausedAt: Date.now() };
    changed.current(now, worthKeeping(now, initialIdea));
  }, [scope, idea, sheet, files, lost, initialIdea]);

  const worth = worthKeeping({ idea, sheet, files }, initialIdea);
  // The question takes the focus on its safe answer; backing out returns it to "Cancel".
  const confirmBack = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const wasAsking = useRef(false);
  useEffect(() => {
    if (confirming) {
      wasAsking.current = true;
      confirmBack.current?.focus();
    } else if (wasAsking.current) cancelButton.current?.focus();
  }, [confirming]);
  const leave = (how: Leave) => {
    switch (leaving(how, worth)) {
      case "keep":
        onClose();
        return;
      case "confirm":
        setConfirming(true);
        return;
      case "close":
        onDiscard();
    }
  };

  // Each new step starts at its first field.
  useEffect(() => {
    body.current?.querySelector<HTMLElement>("input:checked, input, textarea")?.focus();
  }, [phase.kind]);

  const send = (turns: readonly InterviewTurn[], finish: boolean, requestedAgent?: AgentKind) => {
    if (pending.current !== null) void ideaInterviewCancel(pending.current).catch(() => undefined);
    const current = ++roundSequence;
    run.current = current;
    pending.current = current;
    setAlternatives([]);
    setAttemptError("");
    setSteps(NO_STEPS);
    setSince(new Date().getTime());
    dispatch({ type: "send", turns, finish });
    ideaInterviewRound({
      round: current,
      ...(requestedAgent ? { requestedAgent } : {}),
      scope,
      repo,
      idea: idea.trim(),
      turns: [...turns],
      draft: sheet.draft.trim() === "" ? null : sheet.draft,
      files: roundFiles(files),
      finish,
    }).then(
      (round) => {
        if (pending.current === current) pending.current = null;
        if (current === run.current) dispatch({ type: "round", round });
      },
      (error: unknown) => {
        if (pending.current === current) pending.current = null;
        if (current !== run.current) return;
        if (
          typeof error === "object" &&
          error !== null &&
          "kind" in error &&
          error.kind === "interview" &&
          "agent" in error &&
          typeof error.agent === "string" &&
          Object.hasOwn(AGENT_NAME, error.agent)
        ) {
          const reasons: Readonly<Record<string, MessageKey>> = {
            tls: "settings.chatErr_tls",
            unreachable: "settings.chatErr_unreachable",
            timeout: "settings.chatErr_timeout",
            start_failed: "dashboard.chatStartFailed",
            send_failed: "dashboard.chatSendFailed",
          };
          const reason =
            "reason" in error && typeof error.reason === "string"
              ? reasons[error.reason]
              : undefined;
          setAttemptError(
            AGENT_NAME[error.agent as keyof typeof AGENT_NAME] +
              " · " +
              t(reason ?? "interview.agentFailed"),
          );
        }
        dispatch({ type: "round", round: null });
      },
    );
  };

  // A round the person sends: what a restart could not keep is no longer news after it.
  const ask = (turns: readonly InterviewTurn[], finish: boolean, requestedAgent?: AgentKind) => {
    setLost([]);
    send(turns, finish, requestedAgent);
  };

  // A round that was running when the person left goes out again from the stored turns; rounds
  // are stateless in the core, so nothing else is needed (#2062).
  const resend = useRef(send);
  useLayoutEffect(() => {
    resend.current = send;
  });
  const resumed = useRef(paused === null ? null : resumeRound(paused.sheet));
  useEffect(() => {
    const round = resumed.current;
    if (round !== null) resend.current(round.turns, round.finish);
  }, []);

  // Every way in (picker, paste, drop) ends here, so the limits and messages are the same.
  const addIncoming = (incoming: readonly IncomingFile[]) => {
    if (incoming.length === 0) return;
    const { taken: accepted, refused } = takeInterviewFiles(incoming, held.current, new Date());
    setProblem(
      refused.map(({ name, reason }) =>
        t("newTask.fileProblem", {
          name: name || "?",
          problem: t(interviewRefusalText(reason), {
            image: formatBytes(INTERVIEW_MAX_IMAGE_BYTES),
            text: formatBytes(INTERVIEW_MAX_TEXT_BYTES),
            total: formatBytes(INTERVIEW_MAX_TOTAL_BYTES),
            max: String(INTERVIEW_MAX_FILES),
          }),
        }),
      ),
    );
    for (const { file, kind, name } of accepted) {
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
          setFiles((list) => [...list, entry]);
        },
        () => {
          setProblem((lines) => [
            ...lines,
            t("newTask.fileProblem", { name, problem: t("newTask.fileUnreadable") }),
          ]);
        },
      );
    }
  };

  // Pastes and shell drops reach the sheet through document-wide listeners; the newest handler
  // and state are read through refs.
  const incoming = useRef(addIncoming);
  const open = useRef(!busy);
  useLayoutEffect(() => {
    incoming.current = addIncoming;
    open.current = !busy;
  });
  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      if (event.defaultPrevented || !open.current) return;
      const pasted = filesOf(event.clipboardData);
      if (pasted.length === 0) return;
      event.preventDefault();
      void taken(pasted).then((list) => {
        incoming.current(list.map(fromFile));
      });
    };
    // The paste command needs a field: without one, the sheet's first field takes the focus.
    const onKey = (event: KeyboardEvent) => {
      if (!isPasteKey(event, MAC) || isTextEntry(document.activeElement)) return;
      body.current?.querySelector<HTMLElement>("textarea")?.focus();
    };
    const onShell = (event: ShellDrag) => {
      const node = dialog.current;
      const rect = node !== null && open.current ? node.getBoundingClientRect() : null;
      const next = shellDrag(event, rect, shellScale(navigator.platform, window.devicePixelRatio));
      setDragging(next.dragging);
      if (next.paths.length === 0) return;
      const paths = next.paths;
      droppedFiles(paths).then(
        (found) => {
          incoming.current(
            found.map((file, i) => fromDropped(paths[i] ?? "", file, droppedFileRead)),
          );
        },
        () => undefined,
      );
    };
    document.addEventListener("paste", onPaste);
    document.addEventListener("keydown", onKey, true);
    const offs = [
      subscribe("tauri://drag-enter", (drag) => {
        onShell({ kind: "enter", position: drag.position });
      }),
      subscribe("tauri://drag-over", (drag) => {
        onShell({ kind: "over", position: drag.position });
      }),
      subscribe("tauri://drag-leave", () => {
        onShell({ kind: "leave" });
      }),
      subscribe("tauri://drag-drop", (drop) => {
        onShell({ kind: "drop", position: drop.position, paths: drop.paths });
      }),
    ];
    return () => {
      document.removeEventListener("paste", onPaste);
      document.removeEventListener("keydown", onKey, true);
      for (const off of offs) off();
    };
  }, []);

  // Page drops (the browser): anywhere on the sheet.
  const onDrag = (event: DragEvent) => {
    if (!carriesFiles([...event.dataTransfer.types])) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.type === "dragleave") {
      const to = event.relatedTarget;
      if (!(to instanceof Node && dialog.current?.contains(to) === true)) setDragging(false);
      return;
    }
    event.dataTransfer.dropEffect = busy ? "none" : "copy";
    setDragging(!busy);
  };
  const onDrop = (event: DragEvent) => {
    setDragging(false);
    if (event.defaultPrevented) return;
    const dropped = [...event.dataTransfer.files];
    if (dropped.length === 0) return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) addIncoming(dropped.map(fromFile));
  };

  const removeFile = (file: TaskFile) => {
    setFiles((list) => list.filter((f) => f.id !== file.id));
    setProblem([]);
  };

  // Asked so far, the questions on screen included: round 1 never reads "0 questions".
  const done = asked(sheet.turns) + (phase.kind === "asking" ? phase.questions.length : 0);
  const deeper = canGoDeeper(sheet);
  const images = files.some((f) => f.kind !== "text");

  return (
    <dialog
      ref={dialog}
      className={`label-dialog idea-interview${dragging ? " idea-interview--drop" : ""}`}
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      onCancel={(event) => {
        event.preventDefault();
        if (confirming) setConfirming(false);
        else leave("escape");
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") {
          event.preventDefault();
          // Escape never discards: it backs out of the question, else the interview is kept.
          if (confirming) setConfirming(false);
          else leave("escape");
        }
      }}
      onDragEnter={onDrag}
      onDragOver={onDrag}
      onDragLeave={onDrag}
      onDrop={onDrop}
      data-testid={testId}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("interview.title")}
      </h2>
      <p className="label-dialog__hint" id={`${ids}-intro`}>
        {t("interview.intro")}
      </p>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (phase.kind === "start" && idea.trim() !== "") ask([], false);
          else if (phase.kind === "asking") {
            const next = afterAnswers(sheet, phase.questions, phase.answers);
            if (next.check) dispatch({ type: "check", turns: next.turns });
            else ask(next.turns, false);
          } else if (phase.kind === "check") ask(sheet.turns, false);
          else if (phase.kind === "review") onApply(phase.description, idea, files);
        }}
      >
        <div ref={body} className="idea-interview__body">
          {paused !== null && phase.kind !== "start" && (
            <p className="idea-interview__resumed" role="status" data-testid={`${testId}-resumed`}>
              {t("interview.resumed")}
            </p>
          )}
          {lost.length > 0 && (
            <p
              className="label-dialog__hint idea-interview__lost"
              role="alert"
              data-testid={`${testId}-lost`}
            >
              {t(lost.length === 1 ? "interview.lostOne" : "interview.lost", {
                names: formatList(lost),
              })}
            </p>
          )}
          {phase.kind === "start" && (
            <>
              <fieldset className="idea-interview__group">
                <legend className="label-dialog__field">{t("interview.scope")}</legend>
                <div className="idea-interview__scopes">
                  {SCOPES.map(([value, text, hint]) => (
                    <label key={value} className="idea-interview__scope">
                      <input
                        className="visually-hidden"
                        type="radio"
                        name={`${ids}-scope`}
                        checked={scope === value}
                        onChange={() => {
                          setScope(value);
                        }}
                        data-testid={`${testId}-scope-${value}`}
                      />
                      <span className="idea-interview__scope-name">{t(text)}</span>
                      <span className="idea-interview__scope-hint">{t(hint)}</span>
                    </label>
                  ))}
                </div>
              </fieldset>
              <label className="label-dialog__field" htmlFor={`${ids}-idea`}>
                {t("interview.idea")}
              </label>
              <textarea
                id={`${ids}-idea`}
                className="input label-dialog__body"
                rows={5}
                value={idea}
                placeholder={t("interview.ideaPlaceholder")}
                onChange={(event) => {
                  setIdea(event.target.value);
                }}
                data-testid={`${testId}-idea`}
              />
            </>
          )}
          {phase.kind === "busy" && (
            <>
              <InterviewStatus
                steps={steps}
                finish={phase.finish}
                since={since}
                testId={`${testId}-busy`}
                {...(modelWait ? { slowHint: "" } : {})}
              />
              {modelWait &&
                alternatives
                  .filter((agent) => agent !== activeAgent)
                  .map((agent) => (
                    <button
                      type="button"
                      data-testid={`${testId}-switch-${agent}`}
                      key={agent}
                      onClick={() => {
                        ask(sheet.turns, phase.finish, agent);
                      }}
                    >
                      {t("interview.switchAgent", { agent: AGENT_NAME[agent] })}
                    </button>
                  ))}
            </>
          )}
          {phase.kind === "asking" && (
            <>
              <p className="label-dialog__hint">{t("interview.skipHint")}</p>
              {phase.questions.map((question, at) => (
                <QuestionField
                  key={`${String(done)}-${String(at)}`}
                  question={question}
                  number={asked(sheet.turns) + at + 1}
                  answer={phase.answers[at] ?? startAnswer(question)}
                  onChange={(change) => {
                    dispatch({ type: "answer", at, change });
                  }}
                  testId={`${testId}-q${String(at)}`}
                />
              ))}
            </>
          )}
          {phase.kind === "check" && (
            <div className="idea-interview__check" data-testid={`${testId}-check`}>
              <p className="idea-interview__check-text">
                {t("interview.check", { count: String(done) })}
              </p>
              <p className="label-dialog__hint">
                {t("interview.checkHint", { every: String(CHECK_QUESTIONS) })}
              </p>
            </div>
          )}
          {phase.kind === "review" && (
            <>
              <p
                className="idea-interview__stopped"
                role="status"
                data-testid={`${testId}-stopped-${phase.stopped}`}
              >
                {t(STOPPED[phase.stopped], { max: String(MAX_QUESTIONS) })}
              </p>
              <label className="label-dialog__field" htmlFor={`${ids}-description`}>
                {t("interview.description")}
              </label>
              <p className="label-dialog__hint" id={`${ids}-review`}>
                {t("interview.reviewHint")}
              </p>
              <textarea
                id={`${ids}-description`}
                className="input label-dialog__body idea-interview__description"
                rows={12}
                aria-describedby={`${ids}-review`}
                value={phase.description}
                onChange={(event) => {
                  dispatch({ type: "edit", description: event.target.value });
                }}
                data-testid={`${testId}-description`}
              />
              {deeper && (
                <>
                  <label className="label-dialog__field" htmlFor={`${ids}-addition`}>
                    {t("interview.addition")}
                  </label>
                  <textarea
                    id={`${ids}-addition`}
                    className="input idea-interview__addition"
                    rows={2}
                    value={phase.addition}
                    placeholder={t("interview.additionPlaceholder")}
                    onChange={(event) => {
                      dispatch({ type: "addition", text: event.target.value });
                    }}
                    data-testid={`${testId}-addition`}
                  />
                </>
              )}
            </>
          )}
          {phase.kind === "failed" && (
            <p
              className="label-dialog__hint label-dialog__hint--error"
              role="alert"
              data-testid={`${testId}-failed`}
            >
              {attemptError || t("interview.failed")}
            </p>
          )}
          {phase.kind !== "busy" && phase.kind !== "failed" && (
            <section
              className={`idea-interview__files${dragging ? " idea-interview__files--drop" : ""}`}
              aria-labelledby={`${ids}-files`}
              data-testid={`${testId}-files`}
            >
              <h3 className="label-dialog__field idea-interview__files-title" id={`${ids}-files`}>
                {t("interview.files")}
              </h3>
              <FileChips files={files} onRemove={removeFile} testId={testId} />
              <span className="task-dialog__attach idea-interview__attach">
                <Button
                  variant="secondary"
                  aria-describedby={`${ids}-attach`}
                  onClick={() => picker.current?.click()}
                  data-testid={`${testId}-attach`}
                >
                  <Icon name="paperclip" />
                  {t("newTask.attach")}
                </Button>
                <span className="task-dialog__paste" aria-hidden="true">
                  {dragging ? t("interview.dropHere") : t("interview.pasteHint", { mod: MOD })}
                </span>
              </span>
              <p className="label-dialog__hint idea-interview__files-hint" id={`${ids}-attach`}>
                {t("interview.filesHint", {
                  image: formatBytes(INTERVIEW_MAX_IMAGE_BYTES),
                  text: formatBytes(INTERVIEW_MAX_TEXT_BYTES),
                  max: String(INTERVIEW_MAX_FILES),
                })}
              </p>
              {sheet.imagesUnseen && images && (
                <p className="label-dialog__hint" data-testid={`${testId}-images-unseen`}>
                  {t("interview.imagesUnseen")}
                </p>
              )}
              {problem.length > 0 && (
                <ErrorBar message={problem.join(" ")} testId={`${testId}-file-error`} />
              )}
              <input
                ref={picker}
                type="file"
                multiple
                accept={INTERVIEW_ACCEPT}
                hidden
                onChange={(event) => {
                  addIncoming([...(event.target.files ?? [])].map(fromFile));
                  event.target.value = "";
                }}
                data-testid={`${testId}-picker`}
              />
            </section>
          )}
        </div>
        {confirming ? (
          <div
            className="label-dialog__actions idea-interview__actions idea-interview__confirm"
            role="group"
            aria-labelledby={`${ids}-confirm`}
            data-testid={`${testId}-confirm`}
          >
            <p className="idea-interview__confirm-text" id={`${ids}-confirm`} role="alert">
              {t("interview.confirmDiscard")}
            </p>
            <Button
              variant="secondary"
              ref={confirmBack}
              onClick={() => {
                setConfirming(false);
              }}
              data-testid={`${testId}-confirm-back`}
            >
              {t("interview.confirmBack")}
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                setConfirming(false);
                leave("pause");
              }}
              data-testid={`${testId}-confirm-pause`}
            >
              {t("interview.pause")}
            </Button>
            <Button variant="primary" onClick={onDiscard} data-testid={`${testId}-confirm-discard`}>
              {t("interview.confirmDiscardButton")}
            </Button>
          </div>
        ) : (
          <div className="label-dialog__actions idea-interview__actions">
            {sheet.rounds > 0 && (
              <span className="idea-interview__count" data-testid={`${testId}-count`}>
                {t(done === 1 ? "interview.progressOne" : "interview.progress", {
                  round: String(sheet.rounds),
                  count: String(done),
                })}
              </span>
            )}
            <Button
              variant="secondary"
              ref={cancelButton}
              onClick={() => {
                leave("cancel");
              }}
              data-testid={`${testId}-${phase.kind === "review" ? "discard" : "cancel"}`}
            >
              {phase.kind === "review" ? t("interview.discard") : t("interview.cancel")}
            </Button>
            {worth && (
              <Button
                variant="secondary"
                title={t("interview.pauseHint")}
                onClick={() => {
                  leave("pause");
                }}
                data-testid={`${testId}-pause`}
              >
                {t("interview.pause")}
              </Button>
            )}
            {phase.kind === "asking" && (
              <Button
                variant="secondary"
                onClick={() => {
                  ask(afterAnswers(sheet, phase.questions, phase.answers).turns, true);
                }}
                data-testid={`${testId}-finish`}
              >
                {t("interview.finish")}
              </Button>
            )}
            {phase.kind === "check" && (
              <Button
                variant="secondary"
                onClick={() => {
                  ask(sheet.turns, true);
                }}
                data-testid={`${testId}-write`}
              >
                {t("interview.checkWrite")}
              </Button>
            )}
            {phase.kind === "review" && deeper && (
              <Button
                variant="secondary"
                title={t("interview.deeperHint")}
                onClick={() => {
                  ask(withAddition(sheet.turns, phase.addition), false);
                }}
                data-testid={`${testId}-deeper`}
              >
                {t("interview.deeper")}
              </Button>
            )}
            {phase.kind === "failed" && (
              <Button
                variant="primary"
                onClick={() => {
                  ask(sheet.turns, phase.finish);
                }}
                data-testid={`${testId}-retry`}
              >
                {t("interview.retry")}
              </Button>
            )}
            {phase.kind === "start" && (
              <Button
                variant="primary"
                type="submit"
                disabled={idea.trim() === ""}
                data-testid={`${testId}-start`}
              >
                {t("interview.start")}
              </Button>
            )}
            {phase.kind === "check" && (
              <Button variant="primary" type="submit" data-testid={`${testId}-continue`}>
                {t("interview.checkContinue")}
              </Button>
            )}
            {(phase.kind === "asking" || phase.kind === "busy") && (
              <Button
                variant="primary"
                type="submit"
                busy={busy}
                aria-busy={busy}
                data-testid={`${testId}-next`}
              >
                {t("interview.next")}
              </Button>
            )}
            {phase.kind === "review" && (
              <Button
                variant="primary"
                type="submit"
                disabled={phase.description.trim() === ""}
                data-testid={`${testId}-apply`}
              >
                {t("interview.apply")}
              </Button>
            )}
          </div>
        )}
      </form>
    </dialog>
  );
}

/** One question: the AI's options (its recommendation marked), a skip, and own words. */
function QuestionField({
  question,
  number,
  answer,
  onChange,
  testId,
}: {
  readonly question: InterviewQuestion;
  readonly number: number;
  readonly answer: InterviewAnswer;
  readonly onChange: (change: Partial<InterviewAnswer>) => void;
  readonly testId: string;
}) {
  const ids = useId();
  const hasOptions = question.options.length > 0;
  return (
    <fieldset className="idea-interview__question" data-testid={testId}>
      <legend className="idea-interview__legend">
        <span className="idea-interview__number">
          {t("interview.question", { n: String(number) })}
        </span>
        <span className="idea-interview__text">{question.text}</span>
      </legend>
      {question.why !== "" && (
        <p className="idea-interview__why">{t("interview.why", { why: question.why })}</p>
      )}
      {hasOptions && (
        <div className="idea-interview__options">
          {question.options.map((option, i) => (
            <label key={option} className="idea-interview__option">
              <input
                type="radio"
                name={`${ids}-choice`}
                checked={answer.choice === i}
                onChange={() => {
                  onChange({ choice: i });
                }}
                data-testid={`${testId}-option-${String(i)}`}
              />
              <span className="idea-interview__option-text">{option}</span>
              {question.recommended === i && (
                <span className="idea-interview__badge">{t("interview.recommended")}</span>
              )}
            </label>
          ))}
          <label className="idea-interview__option">
            <input
              type="radio"
              name={`${ids}-choice`}
              checked={answer.choice === null}
              onChange={() => {
                onChange({ choice: null });
              }}
              data-testid={`${testId}-skip`}
            />
            <span className="idea-interview__option-text idea-interview__option-text--muted">
              {t("interview.skip")}
            </span>
          </label>
        </div>
      )}
      <label
        className={hasOptions ? "visually-hidden" : "label-dialog__field"}
        htmlFor={`${ids}-own`}
      >
        {t("interview.own")}
      </label>
      <textarea
        id={`${ids}-own`}
        className="input idea-interview__own"
        rows={2}
        value={answer.text}
        placeholder={t("interview.ownPlaceholder")}
        onChange={(event) => {
          onChange({ text: event.target.value });
        }}
        data-testid={`${testId}-own`}
      />
    </fieldset>
  );
}
