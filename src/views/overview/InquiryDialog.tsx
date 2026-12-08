// A reply to any inquiry (#2368): an e-mail, a chat message, any text or the link of an issue or
// pull request, without an internal issue. Step one takes the inquiry (and images); step two is
// the reply dialog of #1853: the AI draft from what the repository, its history and its
// forge show (live steps), revisions, and the way out the source allows — post on the linked item
// after a confirmation, copy and open it, copy and open the mail program, or copy. "Create as
// task" turns the inquiry into an internal issue that carries its origin, so the reminder to reply
// at the end (#2066) applies. The draft, its translation and the revision are the shared
// `ReplyEditor`, the same as in the reply to an issue's reporter.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { openUrl, type CreatedTask } from "../../core/api";
import type { RepoInfo } from "../../core/repoGroups";
import {
  inquiryDraft,
  inquiryPost,
  inquiryRead,
  replyOpenMail,
  replyTarget,
  type InquiryContext,
} from "../../core/replyApi";
import { copyText } from "../../core/share";
import type { CmdError, PlannedRelease } from "../../core/types";
import { formatBytes, formatLanguageName, t, tp, useLanguage } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { FileChips } from "../../ui/files/FileChips";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { errorText } from "../detail/errors";
import { answeredText, inquiryOutput, replySubject, taskSeed } from "./inquiryModel";
import {
  INTERVIEW_ACCEPT,
  INTERVIEW_MAX_FILES,
  INTERVIEW_MAX_IMAGE_BYTES,
  INTERVIEW_MAX_TEXT_BYTES,
  roundFiles,
} from "./interviewFiles";
import { inquiryLanguage } from "./replyLanguage";
import { loadErrorText } from "./loadError";
import { NewTaskDialog } from "./NewTaskDialog";
import {
  ReplyConfirm,
  ReplyEditor,
  ReplyOriginLine,
  ReplyPosted,
  ReplyQuote,
  useReplyDraft,
} from "./ReplyEditor";
import { mailtoLink, originRef } from "./replyModel";
import { ReplyTranslated } from "./ReplyTranslated";
import { useReplyTranslation } from "./useReplyTranslation";
import { fromFile } from "./taskDrop";
import { useFileIntake } from "./useFileIntake";
import "../dashboard/LabelDialog.css";
import "./NewTaskDialog.css";
import "./IdeaInterview.css";
import "./ReplyDialog.css";

const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const MOD = MAC ? "⌘" : "Ctrl+";

function readReason(error: unknown): string {
  if (typeof error === "object" && error !== null && "kind" in error) {
    const { kind, reason } = error as CmdError & { readonly reason?: string };
    if (kind === "reply" && reason === "no_account") return t("inquiry.reasonNoAccount");
    if (kind === "reply" && reason === "no_origin") return t("reply.reasonNoOrigin");
  }
  return loadErrorText(error);
}

type Mailed = "opened" | "long" | "failed";

export function InquiryDialog({
  repos,
  repo: firstRepo,
  releasesOf,
  onClose,
}: {
  /** The repositories to choose from. */
  readonly repos: readonly RepoInfo[];
  /** The repository key chosen at the start. */
  readonly repo: string | null;
  /** The open releases of a repository, for a task created from the inquiry. */
  readonly releasesOf: (account: string, repo: string) => readonly PlannedRelease[] | null;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const ids = useId();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const [repoKey, setRepoKey] = useState<string>(
    () => repos.find((r) => r.key === firstRepo)?.key ?? repos[0]?.key ?? "",
  );
  const repo = repos.find((r) => r.key === repoKey) ?? null;
  const [input, setInput] = useState("");
  const [reading, setReading] = useState(false);
  const [readError, setReadError] = useState<string | null>(null);
  const [context, setContext] = useState<InquiryContext | null>(null);

  const editor = useReplyDraft();
  const { ai, draft } = editor;
  const [latest, setLatest] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [posting, setPosting] = useState(false);
  const [postError, setPostError] = useState<string | null>(null);
  const [posted, setPosted] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [subject, setSubject] = useState("");
  const [subjectEdited, setSubjectEdited] = useState(false);
  const [mailed, setMailed] = useState<Mailed | null>(null);
  const [pasting, setPasting] = useState(false);
  const [marked, setMarked] = useState(false);
  const [tasking, setTasking] = useState(false);
  const [task, setTask] = useState<number | null>(null);
  const app = useLanguage();

  const busy = reading || editor.drafting || posting;
  const intake = useFileIntake(dialog, !busy && !tasking);

  const read = () => {
    if (repo === null || input.trim() === "" || reading) return;
    setReading(true);
    setReadError(null);
    inquiryRead(repo.account, repo.fullName, input).then(
      (found) => {
        setReading(false);
        setContext(found);
        setLatest(found.latest);
        setSubject(replySubject(found.subject));
        setSubjectEdited(false);
      },
      (error: unknown) => {
        setReading(false);
        setReadError(t("inquiry.readFailed", { reason: readReason(error) }));
      },
    );
  };

  const back = () => {
    if (busy) return;
    editor.reset();
    setContext(null);
    setPostError(null);
    setPosted(null);
    setCopied(null);
    setMailed(null);
    setPasting(false);
    setMarked(false);
    setTask(null);
  };

  const output = context === null ? null : inquiryOutput(context);
  const origin = context?.target?.origin ?? null;
  const poster = context?.target?.poster ?? null;
  const mail = output === "mail";
  const address = origin?.email ?? null;
  const answered = context === null ? null : answeredText(context, latest);
  // What was asked, in its own language: the one a contact form names ("Sprache  Russisch (ru)"),
  // else the one its message is written in, not the form's labels around it.
  const requestText = answered?.text ?? "";
  const requestLang = inquiryLanguage(requestText);

  const runDraft = (revise: boolean) => {
    if (context === null || repo === null || busy) return;
    editor.start(
      revise,
      ({ previous, instruction, history, run }) =>
        inquiryDraft({
          account: repo.account,
          repo: repo.fullName,
          originUrl: origin?.url ?? null,
          sameRepo: context.same_repo,
          request: {
            source: context.source,
            template: null,
            previous,
            instruction,
            history,
            subject: context.subject,
            latest,
            task_opened: task !== null,
            language: requestLang,
          },
          files: roundFiles(intake.files),
          draft: run,
        }),
      (result) => {
        if (mail && !subjectEdited && subject.trim() === "" && result.subject !== null) {
          setSubject(result.subject);
        }
      },
    );
  };

  const post = () => {
    if (origin === null || posting) return;
    setPosting(true);
    setPostError(null);
    inquiryPost(origin.url, draft).then(
      (done) => {
        setPosting(false);
        setConfirming(false);
        setPosted(done.url);
      },
      (error: unknown) => {
        setPosting(false);
        setConfirming(false);
        setPostError(t("reply.postFailed", { reason: errorText(error) }));
      },
    );
  };

  const copy = async () => {
    const ok = await copyText(draft);
    setCopied(ok ? t("inquiry.copied") : t("reply.copyFailed"));
  };

  const copyAndOpen = async () => {
    if (origin === null) return;
    const ok = await copyText(draft);
    setCopied(ok ? t("reply.copiedPaste") : t("reply.copyFailed"));
    if (ok) {
      setPasting(true);
      void openUrl(origin.url).catch(() => undefined);
    }
  };

  const copyAndMail = async () => {
    if (address === null) return;
    const ok = await copyText(draft);
    const link = mailtoLink(address, subject, draft);
    try {
      await replyOpenMail(link.url);
      setMailed(link.withBody ? "opened" : "long");
    } catch {
      setMailed("failed");
    }
    setCopied(ok ? null : t("reply.copyFailed"));
  };

  // The task is created: the reminder to reply at the end watches it (#2066), and a new draft
  // says the team looks at it.
  const taskDone = (created: CreatedTask, body: string) => {
    setTasking(false);
    setTask(created.number);
    if (repo === null || context === null || origin === null) return;
    replyTarget({
      account: repo.account,
      repo: repo.fullName,
      url: created.html_url,
      body,
      author: "",
      number: created.number,
      title: created.title,
      open: true,
    }).catch(() => undefined);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape" || tasking) return;
    event.preventDefault();
    event.stopPropagation();
    if (confirming) {
      if (!posting) setConfirming(false);
    } else if (!busy) onClose();
  };

  const source = context?.source ?? null;
  const sourceText =
    context === null || source === null
      ? ""
      : context.read_error !== null
        ? t("inquiry.sourceUnread", { reason: loadErrorText({ kind: context.read_error }) })
        : source.from === "mail"
          ? t("inquiry.sourceMail")
          : source.from === "origin"
            ? tp("inquiry.sourceForge", source.comments.length, { login: poster?.login ?? "" })
            : t("inquiry.sourcePasted");
  const done = posted !== null || marked;
  const locked = busy || done;
  const empty = draft.trim() === "";
  const lastComment = source?.comments[source.comments.length - 1];
  const seed = context === null ? "" : taskSeed(context, latest);

  // What was asked, read in the app language when written in another one (#2368); the reply's
  // translation is the shared editor's.
  const requestTr = useReplyTranslation(requestText, requestLang, app, {
    enabled: ai.state === "ready" && context !== null,
    shown: true,
  });

  return (
    <dialog
      ref={dialog}
      className="label-dialog reply-dialog inquiry-dialog"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
      }}
      onKeyDown={onKeyDown}
      onDragEnter={intake.onDrag}
      onDragOver={intake.onDrag}
      onDragLeave={intake.onDrag}
      onDrop={intake.onDrop}
      data-testid="inquiry-dialog"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("inquiry.title")}
      </h2>

      {context === null && (
        <>
          <p className="label-dialog__text">{t("inquiry.intro")}</p>
          {repos.length === 0 ? (
            <p className="label-dialog__hint" data-testid="inquiry-no-repo">
              {t("inquiry.noRepo")}
            </p>
          ) : (
            <label className="label-dialog__run">
              <span>{t("inquiry.repo")}</span>
              <select
                className="input"
                value={repoKey}
                disabled={reading}
                onChange={(event) => {
                  setRepoKey(event.target.value);
                }}
                data-testid="inquiry-repo"
              >
                {repos.map((r) => (
                  <option key={r.key} value={r.key}>
                    {r.fullName}
                  </option>
                ))}
              </select>
            </label>
          )}
          <label className="label-dialog__field" htmlFor={`${ids}-input`}>
            {t("inquiry.input")}
          </label>
          <textarea
            id={`${ids}-input`}
            className="input label-dialog__body reply-dialog__draft"
            value={input}
            placeholder={t("inquiry.inputPlaceholder")}
            readOnly={reading}
            rows={9}
            onChange={(event) => {
              setInput(event.target.value);
            }}
            data-testid="inquiry-input"
          />
          <section
            className={`idea-interview__files${intake.dragging ? " idea-interview__files--drop" : ""}`}
            aria-labelledby={`${ids}-files`}
            data-testid="inquiry-files"
          >
            <h3 className="label-dialog__field idea-interview__files-title" id={`${ids}-files`}>
              {t("inquiry.files")}
            </h3>
            <FileChips files={intake.files} onRemove={intake.remove} testId="inquiry" />
            <span className="task-dialog__attach idea-interview__attach">
              <Button
                variant="secondary"
                aria-describedby={`${ids}-attach`}
                onClick={() => {
                  picker.current?.click();
                }}
                data-testid="inquiry-attach"
              >
                <Icon name="paperclip" />
                {t("newTask.attach")}
              </Button>
              <span className="task-dialog__paste" aria-hidden="true">
                {intake.dragging ? t("interview.dropHere") : t("interview.pasteHint", { mod: MOD })}
              </span>
            </span>
            <p className="label-dialog__hint idea-interview__files-hint" id={`${ids}-attach`}>
              {t("interview.filesHint", {
                image: formatBytes(INTERVIEW_MAX_IMAGE_BYTES),
                text: formatBytes(INTERVIEW_MAX_TEXT_BYTES),
                max: String(INTERVIEW_MAX_FILES),
              })}
            </p>
            {intake.problem.length > 0 && (
              <ErrorBar message={intake.problem.join(" ")} testId="inquiry-file-error" />
            )}
            <input
              ref={picker}
              type="file"
              multiple
              accept={INTERVIEW_ACCEPT}
              hidden
              onChange={(event) => {
                intake.add([...(event.target.files ?? [])].map(fromFile));
                event.target.value = "";
              }}
              data-testid="inquiry-picker"
            />
          </section>
          {reading && (
            <p className="label-dialog__hint" role="status" data-testid="inquiry-reading">
              {t("inquiry.reading")}
            </p>
          )}
          {readError !== null && <ErrorBar message={readError} testId="inquiry-read-error" />}
        </>
      )}

      {context !== null && repo !== null && (
        <>
          <div className="reply-dialog__origin" data-testid="inquiry-origin">
            <span className="reply-dialog__label">{t("inquiry.repo")}</span>
            <bdi className="reply-dialog__ref">{repo.fullName}</bdi>
          </div>
          {origin !== null && (
            <ReplyOriginLine
              label={t(mail ? "reply.originMail" : "inquiry.kindForge")}
              origin={origin}
              mail={mail}
              testId="inquiry-target"
              openTestId="inquiry-open-origin"
            />
          )}
          {output === "copy" && (
            <p className="label-dialog__hint" data-testid="inquiry-kind-text">
              {t("inquiry.kindText")}
            </p>
          )}
          <p className="label-dialog__hint" data-testid="inquiry-source">
            {sourceText} {t("inquiry.researchHint")}
          </p>

          {lastComment !== undefined && context.latest && (
            <div className="inquiry-dialog__answer" data-testid="inquiry-answer-to">
              <span className="reply-dialog__label">{t("inquiry.answerTo")}</span>
              <label className="label-dialog__label">
                <input
                  type="checkbox"
                  checked={latest}
                  disabled={locked}
                  onChange={(event) => {
                    setLatest(event.target.checked);
                  }}
                  data-testid="inquiry-latest"
                />
                <span>{t("inquiry.latest")}</span>
              </label>
              {latest && answered !== null && (
                <ReplyQuote
                  by={
                    answered.author === null
                      ? null
                      : t("inquiry.answerFrom", { author: `@${answered.author}` })
                  }
                  text={answered.text}
                  lang={requestLang}
                  testId="inquiry-quote"
                />
              )}
            </div>
          )}

          {requestTr.needed && (
            <ReplyTranslated
              title={t("inquiry.requestTranslation", {
                source: requestLang === null ? "" : formatLanguageName(requestLang),
                language: formatLanguageName(app),
              })}
              lang={app}
              translation={requestTr}
              testId="inquiry-request-translation"
            />
          )}

          <ReplyEditor
            state={editor}
            consentText={t("inquiry.aiConsent")}
            locked={locked}
            busy={busy}
            done={done}
            replyLang={requestLang}
            onDraft={runDraft}
            testId="inquiry"
          />

          {mail && (
            <div className="reply-dialog__subject">
              <label className="label-dialog__field" htmlFor={`${ids}-subject`}>
                {t("reply.mailSubject")}
              </label>
              <input
                id={`${ids}-subject`}
                className="input"
                value={subject}
                maxLength={200}
                readOnly={locked}
                onChange={(event) => {
                  setSubject(event.target.value);
                  setSubjectEdited(true);
                }}
                data-testid="inquiry-mail-subject"
              />
            </div>
          )}
          {mail && mailed !== null && (
            <p className="label-dialog__hint" role="status" data-testid="inquiry-mailed">
              {mailed === "opened"
                ? t("reply.mailOpened")
                : mailed === "long"
                  ? t("reply.mailTooLong")
                  : t("reply.mailOpenFailed", { address: address ?? "" })}
            </p>
          )}
          {output === "copy_open" && origin !== null && !done && (
            <p className="label-dialog__hint" data-testid="inquiry-no-account">
              {t("reply.noAccount", { host: new URL(origin.url).host })}
            </p>
          )}
          {output === "post" && poster !== null && origin !== null && posted === null && (
            <p className="label-dialog__hint" data-testid="inquiry-post-as">
              {t("reply.postAs", {
                login: poster.login,
                label: poster.label,
                target: originRef(origin),
              })}
            </p>
          )}
          {postError !== null && <ErrorBar message={postError} testId="inquiry-post-error" />}
          {copied !== null && (
            <p className="label-dialog__hint" role="status" data-testid="inquiry-copied">
              {copied}
            </p>
          )}
          {marked && (
            <div className="reply-dialog__done" role="status" data-testid="inquiry-marked">
              <span>{t("inquiry.markedPosted")}</span>
            </div>
          )}
          {posted !== null && <ReplyPosted url={posted} testId="inquiry" />}

          <div className="inquiry-dialog__task" data-testid="inquiry-task">
            {task === null ? (
              <>
                <p className="label-dialog__hint">{t("inquiry.createTaskHint")}</p>
                <Button
                  variant="secondary"
                  className="reply-dialog__small"
                  disabled={busy}
                  onClick={() => {
                    setTasking(true);
                  }}
                  data-testid="inquiry-create-task"
                >
                  <Icon name="plus" />
                  {t("inquiry.createTask")}
                </Button>
              </>
            ) : (
              <p className="label-dialog__hint" role="status" data-testid="inquiry-task-created">
                {t("inquiry.taskCreated", { number: String(task) })}
              </p>
            )}
          </div>
        </>
      )}

      <div className="label-dialog__actions">
        {context !== null && !done && (
          <Button
            variant="secondary"
            className="inquiry-dialog__back"
            disabled={busy}
            onClick={back}
            data-testid="inquiry-back"
          >
            {t("inquiry.back")}
          </Button>
        )}
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid="inquiry-close">
          {t("reply.close")}
        </Button>
        {context === null && (
          <Button
            variant="primary"
            busy={reading}
            aria-busy={reading}
            disabled={repo === null || input.trim() === ""}
            onClick={read}
            data-testid="inquiry-next"
          >
            {t("inquiry.next")}
          </Button>
        )}
        {output === "copy" && (
          <Button
            variant="primary"
            busy={busy}
            disabled={empty}
            onClick={() => {
              void copy();
            }}
            data-testid="inquiry-copy"
          >
            {t("inquiry.copy")}
          </Button>
        )}
        {output === "mail" && (
          <Button
            variant="primary"
            busy={busy}
            disabled={empty}
            onClick={() => {
              void copyAndMail();
            }}
            data-testid="inquiry-copy-mail"
          >
            {t("reply.copyMail")}
          </Button>
        )}
        {output === "copy_open" && !marked && (
          <Button
            variant={pasting ? "secondary" : "primary"}
            busy={busy}
            disabled={empty}
            onClick={() => {
              void copyAndOpen();
            }}
            data-testid="inquiry-copy-open"
          >
            {t("reply.copyOpen")}
          </Button>
        )}
        {output === "copy_open" && !marked && (
          <Button
            variant={pasting ? "primary" : "secondary"}
            disabled={busy}
            onClick={() => {
              setMarked(true);
              setCopied(null);
            }}
            data-testid="inquiry-mark-posted"
          >
            {t("reply.markPosted")}
          </Button>
        )}
        {output === "post" && posted === null && (
          <Button
            variant="primary"
            busy={busy}
            disabled={empty}
            onClick={() => {
              setPostError(null);
              setConfirming(true);
            }}
            data-testid="inquiry-post"
          >
            {t("reply.post")}
          </Button>
        )}
      </div>

      {confirming && origin !== null && poster !== null && (
        <ReplyConfirm
          url={origin.url}
          poster={poster}
          text={t("inquiry.confirmText")}
          posting={posting}
          onCancel={() => {
            setConfirming(false);
          }}
          onPost={post}
          testId="inquiry"
        />
      )}

      {tasking && repo !== null && context !== null && (
        <NewTaskDialog
          seed={seed}
          target={{
            account: repo.account,
            repo: repo.fullName,
            forge: repo.kind,
            releases: releasesOf(repo.account, repo.fullName),
          }}
          onDone={(created) => {
            taskDone(created, seed);
          }}
          onClose={() => {
            setTasking(false);
          }}
        />
      )}
    </dialog>
  );
}
