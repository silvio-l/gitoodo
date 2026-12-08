// Reply to an external reporter (#1853): a sheet over the issue sheet. It reads the origin fresh,
// lets the user's AI draft from the reporter's text and the state as facts (the core strips
// internals), revises on short instructions, and posts only after a confirmation that names the
// target and the account. Without an account on the origin's forge: copy and open the origin. A
// reporter known only by e-mail (#2066) gets the reply through the person's own mail program
// (copied, and a `mailto:` link with subject and text); "Sent" then notes it on the issue. The
// draft, its translation into the app language and the revision are the shared `ReplyEditor`.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { openUrl } from "../../core/api";
import {
  replyContext,
  replyDraft,
  replyMailSent,
  replyOpenMail,
  replyPost,
  type PostedReply,
  type ReplyContext,
  type ReplyStage,
} from "../../core/replyApi";
import { copyText } from "../../core/share";
import type { CmdError, PlannedRelease } from "../../core/types";
import {
  formatLanguageName,
  formatWeekdayDate,
  t,
  tp,
  useLanguage,
  type MessageKey,
} from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { errorText } from "../detail/errors";
import { loadErrorText } from "./loadError";
import {
  ReplyConfirm,
  ReplyEditor,
  ReplyOriginLine,
  ReplyPosted,
  ReplyQuote,
  useReplyDraft,
} from "./ReplyEditor";
import { inquiryLanguage } from "./replyLanguage";
import { ReplyTranslated } from "./ReplyTranslated";
import { useReplyTranslation } from "./useReplyTranslation";
import {
  REPLY_STAGES,
  STAGE_KEY,
  draftSubject,
  mailSubject,
  mailtoLink,
  originRef,
  replyRelease,
  replyStage,
} from "./replyModel";
import type { RepoItem } from "./repoItems";
import "../dashboard/LabelDialog.css";
import "./ReplyDialog.css";

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly error: unknown }
  | { readonly state: "ready"; readonly context: ReplyContext };

const REPLY_REASON: Readonly<Record<string, MessageKey>> = {
  no_account: "reply.reasonNoAccount",
  origin_changed: "reply.reasonOriginChanged",
  no_origin: "reply.reasonNoOrigin",
};

function replyReason(error: unknown): string {
  if (typeof error === "object" && error !== null && "kind" in error) {
    const { kind, reason } = error as CmdError & { readonly reason?: string };
    if (kind === "reply" && reason !== undefined && REPLY_REASON[reason] !== undefined) {
      return t(REPLY_REASON[reason]);
    }
  }
  return errorText(error);
}

/** What "Copy and open e-mail" did: opened with the text, opened without (too long), failed. */
type Mailed = "opened" | "long" | "failed";

function dueText(due: string): string {
  const date = new Date(`${due}T12:00:00`);
  return Number.isNaN(date.getTime()) ? due : formatWeekdayDate(date);
}

export function ReplyDialog({
  item,
  open,
  openPulls,
  releases,
  onPosted,
  onClose,
}: {
  readonly item: RepoItem;
  /** The issue is open on the internal forge. */
  readonly open: boolean;
  /** Open pulls that close the issue. */
  readonly openPulls: number;
  /** The repo's open releases; `null` without release planning. */
  readonly releases: readonly PlannedRelease[] | null;
  /** The reply is out; the note says so in the issue sheet, which reloads its thread. */
  readonly onPosted: (note: string) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    replyContext(item.account, item.repo, item.number).then(
      (context) => {
        if (live) setLoad({ state: "ready", context });
      },
      (error: unknown) => {
        if (live) setLoad({ state: "failed", error });
      },
    );
    return () => {
      live = false;
    };
  }, [item.account, item.repo, item.number, attempt]);

  const editor = useReplyDraft();
  const app = useLanguage();
  const { ai, draft } = editor;

  const planned = replyRelease(releases, item.number);
  const [stage, setStage] = useState<ReplyStage>(() =>
    replyStage(item, open, openPulls, planned?.state ?? null),
  );
  const [nameDue, setNameDue] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [posting, setPosting] = useState(false);
  const [postError, setPostError] = useState<string | null>(null);
  const [posted, setPosted] = useState<PostedReply | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [subject, setSubject] = useState(() => mailSubject(item.title));
  // A subject the person wrote stays; otherwise each draft brings its own (#2066).
  const [subjectEdited, setSubjectEdited] = useState(false);
  const [mailed, setMailed] = useState<Mailed | null>(null);
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(false);
  // A forge origin no account reaches: once the reply was copied and the origin opened, "Mark as
  // posted" is the main step; before that it is offered too, for a reply written there directly.
  const [pasting, setPasting] = useState(false);
  const [sentError, setSentError] = useState<string | null>(null);

  const context = load.state === "ready" ? load.context : null;
  const target = context?.target ?? null;
  const origin = target?.origin ?? null;
  const reporter = origin?.reporter ?? context?.source.reporter ?? null;
  const mail = origin?.found === "email";
  const address = origin?.email ?? null;
  const busy = editor.drafting || posting || sending;

  const runDraft = (revise: boolean) => {
    if (context === null || origin === null || busy) return;
    editor.start(
      revise,
      ({ previous, instruction, history, run }) =>
        replyDraft(
          { account: item.account, repo: item.repo, number: item.number },
          origin.url,
          {
            source: context.source,
            facts: { stage, release: planned?.release ?? null, name_due: nameDue },
            template: null,
            previous,
            instruction,
            history,
            title: item.title,
          },
          run,
        ),
      (result) => {
        if (mail && !subjectEdited) setSubject(draftSubject(result.subject, item.title));
      },
    );
  };

  const post = () => {
    if (origin === null || posting) return;
    setPosting(true);
    setPostError(null);
    replyPost({
      account: item.account,
      repo: item.repo,
      number: item.number,
      originUrl: origin.url,
      body: draft,
    }).then(
      (done) => {
        setPosting(false);
        setConfirming(false);
        setPosted(done);
        onPosted(t("reply.posted"));
      },
      (error: unknown) => {
        setPosting(false);
        setConfirming(false);
        setPostError(t("reply.postFailed", { reason: replyReason(error) }));
      },
    );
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

  // The e-mail reply (#2066): copied first, so a link without the text still has it at hand.
  const copyAndMail = async () => {
    if (address === null) return;
    setSentError(null);
    const ok = await copyText(draft);
    const link = mailtoLink(address, subject, draft);
    try {
      await replyOpenMail(link.url);
      setMailed(link.withBody ? "opened" : "long");
      setCopied(ok ? null : t("reply.copyFailed"));
    } catch {
      setMailed("failed");
      setCopied(ok ? null : t("reply.copyFailed"));
    }
  };

  const markSent = () => {
    if (origin === null || sending) return;
    setSending(true);
    setSentError(null);
    replyMailSent({
      account: item.account,
      repo: item.repo,
      number: item.number,
      originUrl: origin.url,
      body: draft,
    }).then(
      () => {
        setSending(false);
        setSent(true);
        setCopied(null);
        onPosted(t(mail ? "reply.sentDone" : "reply.pastedDone"));
      },
      (error: unknown) => {
        setSending(false);
        setSentError(t("reply.sentFailed", { reason: replyReason(error) }));
      },
    );
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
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
        ? t("reply.sourceUnread", { reason: loadErrorText({ kind: context.read_error }) })
        : source.from === "mail"
          ? t("reply.sourceMail")
          : source.from === "pasted"
            ? t("reply.sourcePasted")
            : source.from === "issue"
              ? tp("reply.sourceIssue", source.comments.length)
              : tp("reply.sourceOrigin", source.comments.length, {
                  login: target?.poster?.login ?? "",
                });
  // Once posted, the text is the reply on the origin: nothing to draft or edit any more.
  const done = posted !== null || sent;
  const locked = busy || done;
  // The reporter's report as the AI reads it (the text copied into the issue, or the origin as the
  // core read it), in its own language and, when that is another one, in the app language below
  // (#2368). The AI answers in that language too.
  const report = source?.text.trim() ?? "";
  const reporterLang = inquiryLanguage(report);
  const reportTr = useReplyTranslation(report, reporterLang, app, {
    enabled: ai.state === "ready" && context !== null,
    shown: true,
  });
  const reportBy =
    reporter === null
      ? t("reply.reportAnon")
      : t("reply.reportFrom", { author: mail ? reporter : `@${reporter}` });
  const due = planned?.release.due ?? null;
  const ref = `${item.repo} #${String(item.number)}`;
  const empty = draft.trim() === "";

  return (
    <dialog
      ref={dialog}
      className="label-dialog reply-dialog"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy || load.state === "loading"}
      onCancel={(event) => {
        event.preventDefault();
      }}
      onKeyDown={onKeyDown}
      data-testid="reply-dialog"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {reporter === null
          ? t("reply.titleAnon")
          : t(mail ? "reply.titleName" : "reply.title", { reporter })}
      </h2>

      {load.state === "loading" && (
        <p className="label-dialog__text" role="status" data-testid="reply-loading">
          {t("reply.loading")}
        </p>
      )}
      {load.state === "failed" && (
        <ErrorBar
          message={t("reply.loadFailed", { reason: loadErrorText(load.error) })}
          actionLabel={t("reply.retry")}
          onAction={() => {
            setLoad({ state: "loading" });
            setAttempt((n) => n + 1);
          }}
          testId="reply-load-error"
        />
      )}

      {context !== null && origin !== null && (
        <>
          <ReplyOriginLine
            label={t(mail ? "reply.originMail" : "reply.origin")}
            origin={origin}
            mail={mail}
            testId="reply-origin"
            openTestId="reply-open-origin"
          />
          <p className="label-dialog__hint" data-testid="reply-source">
            {sourceText} {t("reply.internalsHint")}
          </p>

          {report !== "" && (
            <ReplyQuote by={reportBy} text={report} lang={reporterLang} testId="reply-report" />
          )}
          {report !== "" && reportTr.needed && (
            <ReplyTranslated
              title={t("reply.reportTranslation", {
                source: reporterLang === null ? "" : formatLanguageName(reporterLang),
                language: formatLanguageName(app),
              })}
              lang={app}
              translation={reportTr}
              testId="reply-report-translation"
            />
          )}

          <div className="reply-dialog__facts">
            <label className="label-dialog__run">
              <span>{t("reply.stage")}</span>
              <select
                className="input"
                value={stage}
                disabled={locked}
                onChange={(event) => {
                  setStage(event.target.value as ReplyStage);
                }}
                data-testid="reply-stage"
              >
                {REPLY_STAGES.map((s) => (
                  <option key={s} value={s}>
                    {t(STAGE_KEY[s])}
                  </option>
                ))}
              </select>
            </label>
            {planned !== null && (
              <span className="reply-dialog__release" data-testid="reply-release">
                {t("reply.release", { version: planned.release.version })}
              </span>
            )}
            {due !== null && (
              <label className="label-dialog__label">
                <input
                  type="checkbox"
                  checked={nameDue}
                  disabled={busy}
                  onChange={(event) => {
                    setNameDue(event.target.checked);
                  }}
                  data-testid="reply-name-due"
                />
                <span>{t("reply.nameDue", { date: dueText(due) })}</span>
              </label>
            )}
          </div>

          <ReplyEditor
            state={editor}
            consentText={t("reply.aiConsent")}
            locked={locked}
            busy={busy}
            done={done}
            replyLang={reporterLang}
            onDraft={runDraft}
            testId="reply"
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
                data-testid="reply-mail-subject"
              />
            </div>
          )}
          {mail && !done && mailed === null && (
            <p className="label-dialog__hint" data-testid="reply-mail-hint">
              {t("reply.mailHint")}
            </p>
          )}
          {mail && !done && mailed !== null && (
            <p className="label-dialog__hint" role="status" data-testid="reply-mailed">
              {mailed === "opened"
                ? t("reply.mailOpened")
                : mailed === "long"
                  ? t("reply.mailTooLong")
                  : t("reply.mailOpenFailed", { address: address ?? "" })}
            </p>
          )}
          {sentError !== null && <ErrorBar message={sentError} testId="reply-sent-error" />}
          {sent && (
            <div className="reply-dialog__done" role="status" data-testid="reply-sent">
              <span>{t(mail ? "reply.sentDone" : "reply.pastedDone")}</span>
            </div>
          )}
          {!mail && target?.poster === null && (
            <p className="label-dialog__hint" data-testid="reply-no-account">
              {t("reply.noAccount", { host: new URL(origin.url).host })}
            </p>
          )}
          {target?.poster != null && posted === null && (
            <p className="label-dialog__hint" data-testid="reply-post-as">
              {t("reply.postAs", {
                login: target.poster.login,
                label: target.poster.label,
                target: originRef(origin),
              })}
            </p>
          )}
          {postError !== null && <ErrorBar message={postError} testId="reply-post-error" />}
          {copied !== null && (
            <p className="label-dialog__hint" role="status" data-testid="reply-copied">
              {copied}
            </p>
          )}
          {posted !== null && (
            <ReplyPosted url={posted.url} testId="reply">
              {posted.note === "failed" && (
                <p className="label-dialog__hint label-dialog__hint--error">
                  {t("reply.noteFailed", {
                    reason: errorText({ kind: posted.note_error ?? "" }),
                  })}
                </p>
              )}
            </ReplyPosted>
          )}
        </>
      )}

      <div className="label-dialog__actions">
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid="reply-close">
          {t("reply.close")}
        </Button>
        {mail && !sent && (
          <Button
            variant={mailed === null ? "primary" : "secondary"}
            busy={busy}
            disabled={empty}
            onClick={() => {
              void copyAndMail();
            }}
            data-testid="reply-copy-mail"
          >
            {t("reply.copyMail")}
          </Button>
        )}
        {mail && !sent && mailed !== null && (
          <Button
            variant="primary"
            busy={sending}
            aria-busy={sending}
            disabled={empty}
            onClick={markSent}
            data-testid="reply-mark-sent"
          >
            {t(sending ? "reply.markingSent" : "reply.markSent")}
          </Button>
        )}
        {!mail && !sent && target !== null && target.poster === null && (
          <Button
            variant={pasting ? "secondary" : "primary"}
            busy={busy}
            disabled={empty}
            onClick={() => {
              void copyAndOpen();
            }}
            data-testid="reply-copy-open"
          >
            {t("reply.copyOpen")}
          </Button>
        )}
        {!mail && !sent && target?.poster === null && (
          <Button
            variant={pasting || empty ? "primary" : "secondary"}
            busy={sending}
            aria-busy={sending}
            onClick={markSent}
            data-testid="reply-mark-posted"
          >
            {t(sending ? "reply.markingSent" : "reply.markPosted")}
          </Button>
        )}
        {target?.poster != null && posted === null && (
          <Button
            variant="primary"
            busy={busy}
            disabled={empty}
            onClick={() => {
              setPostError(null);
              setConfirming(true);
            }}
            data-testid="reply-post"
          >
            {t("reply.post")}
          </Button>
        )}
      </div>

      {confirming && origin !== null && target?.poster != null && (
        <ReplyConfirm
          url={origin.url}
          poster={target.poster}
          text={t("reply.confirmText")}
          note={
            target.same_issue ? undefined : (
              <p className="label-dialog__hint">{t("reply.confirmNote", { ref })}</p>
            )
          }
          posting={posting}
          onCancel={() => {
            setConfirming(false);
          }}
          onPost={post}
          testId="reply"
        />
      )}
    </dialog>
  );
}
