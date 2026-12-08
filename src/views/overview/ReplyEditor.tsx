// The one way to write a reply to someone outside the team, shared by both reply dialogs: the
// reply to an issue's reporter (#1853, `ReplyDialog`) and the reply to any inquiry (#2368,
// `InquiryDialog`). Here live what they have in common: whether the AI may draft (with the
// one-time consent), the draft with its live steps, the revision on a short instruction, the
// origin line, the confirmation before posting, and the reply's translation
// into the app language below the original, only to read. Each dialog keeps what is its own:
// the facts or the inquiry, the outputs (post, copy and open, mail, mark as posted).

import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { agentErrorReason, agentStatus } from "../../core/agent";
import { getSettings, openUrl, saveSettings, subscribe } from "../../core/api";
import type { ReplyDraft, ReplyRevision, ReplyTarget } from "../../core/replyApi";
import { formatLanguageName, t, useLanguage, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { InterviewStatus } from "./InterviewStatus";
import { NO_STEPS, addStep, replyStepText, type RoundSteps } from "./interviewSteps";
import { guessLanguage, type TextLang } from "./replyLanguage";
import { originRef } from "./replyModel";
import { ReplyTranslated } from "./ReplyTranslated";
import { useReplyTranslation } from "./useReplyTranslation";
import "../dashboard/LabelDialog.css";
import "./ReplyDialog.css";

/** What the AI can do here: draft, draft after the one-time consent, or manual editing. */
type Ai = "checking" | "ready" | "consent" | "store" | "missing";

const AI_REASON: Readonly<Record<string, MessageKey>> = {
  timeout: "reply.reasonAiTimeout",
  empty: "reply.reasonAiFailed",
  turn_failed: "reply.reasonAiFailed",
  start_failed: "reply.reasonAiStart",
  send_failed: "reply.reasonAiStart",
  not_installed: "reply.aiMissing",
  not_logged_in: "reply.aiMissing",
  store_build: "reply.aiStore",
};

interface ReplyAi {
  readonly state: Ai;
  readonly consentBusy: boolean;
  readonly consentFailed: boolean;
  /** The one-time consent to hand the text to the person's AI agent. */
  readonly accept: () => void;
}

/** Whether the AI may draft: an agent is there and the person agreed once. */
function useReplyAi(): ReplyAi & { readonly set: (state: Ai) => void } {
  const [state, setState] = useState<Ai>("checking");
  useEffect(() => {
    let live = true;
    Promise.all([agentStatus(), getSettings()]).then(
      ([status, settings]) => {
        if (!live) return;
        if (status.state === "unavailable_in_store") setState("store");
        else if (status.state !== "available") setState("missing");
        else setState(settings.ai?.agent_consent === true ? "ready" : "consent");
      },
      () => {
        if (live) setState("missing");
      },
    );
    return () => {
      live = false;
    };
  }, []);

  const [consentBusy, setConsentBusy] = useState(false);
  const [consentFailed, setConsentFailed] = useState(false);
  const accept = () => {
    if (consentBusy) return;
    setConsentBusy(true);
    setConsentFailed(false);
    void (async () => {
      try {
        const settings = await getSettings();
        const current = settings.ai ?? { language: "app", custom_language: "" };
        await saveSettings({ ...settings, ai: { ...current, agent_consent: true } });
        setConsentBusy(false);
        setState("ready");
      } catch {
        setConsentBusy(false);
        setConsentFailed(true);
      }
    })();
  };
  return { state, consentBusy, consentFailed, accept, set: setState };
}

/** What a draft or a revision hands the dialog's own command. */
interface DraftCall {
  readonly history: readonly ReplyRevision[];
  /** The draft to revise; `null` for a new one. */
  readonly previous: string | null;
  /** What to change, in the person's own words; only with `previous`. */
  readonly instruction: string | null;
  /** The run's number: its live steps carry it. */
  readonly run: number;
}

/** The reply being written: the text, the revision instruction, the AI's run and its steps. */
export interface ReplyDraftState {
  readonly ai: ReplyAi;
  readonly draft: string;
  readonly setDraft: (text: string) => void;
  readonly instruction: string;
  readonly setInstruction: (text: string) => void;
  readonly drafting: boolean;
  readonly error: string | null;
  /** Changes whenever the AI wrote the draft: its translation follows at once. */
  readonly written: number;
  readonly steps: RoundSteps;
  readonly since: number;
  /**
   * Drafts anew or, with `revise`, revises the draft on the instruction through the dialog's own
   * command; `done` gets the result (an e-mail's subject). An older run's answer is dropped.
   */
  readonly start: (
    revise: boolean,
    call: (args: DraftCall) => Promise<ReplyDraft>,
    done?: (result: ReplyDraft) => void,
  ) => void;
  /** Forgets the draft and drops a running one ("Other inquiry"). */
  readonly reset: () => void;
}

export function useReplyDraft(): ReplyDraftState {
  const { set: setAi, ...ai } = useReplyAi();
  const [draft, setDraft] = useState("");
  const [instruction, setInstruction] = useState("");
  const [drafting, setDrafting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [written, setWritten] = useState(0);
  // The running draft's live steps (#2066) and when it began; steps of an older draft are dropped.
  const run = useRef(0);
  const history = useRef<ReplyRevision[]>([]);
  const [steps, setSteps] = useState<RoundSteps>(NO_STEPS);
  const [since, setSince] = useState(0);
  useEffect(
    () =>
      subscribe("reply-progress", ({ draft: id, step }) => {
        if (id === run.current) setSteps((now) => addStep(now, step));
      }),
    [],
  );

  const start: ReplyDraftState["start"] = (revise, call, done) => {
    setDrafting(true);
    setError(null);
    const id = ++run.current;
    setSteps(NO_STEPS);
    setSince(Date.now());
    const previous = draft.trim() !== "" ? draft : null;
    // The instruction stays in the person's language; it never goes through the translation.
    const asked =
      revise && previous !== null && instruction.trim() !== "" ? instruction.trim() : null;
    call({
      previous,
      instruction: asked,
      history: previous === null ? [] : history.current,
      run: id,
    }).then(
      (result) => {
        if (id !== run.current) return;
        setDrafting(false);
        if (previous === null) history.current = [];
        else if (asked !== null) {
          history.current = [
            ...history.current.slice(-31),
            { draft: previous, instruction: asked },
          ];
        }
        setDraft(result.text);
        setWritten((n) => n + 1);
        if (asked !== null) setInstruction("");
        done?.(result);
      },
      (failure: unknown) => {
        if (id !== run.current) return;
        setDrafting(false);
        const reason = agentErrorReason(failure) as string | null;
        if (reason === "consent_missing") {
          setAi("consent");
          return;
        }
        if (reason === "store_build") setAi("store");
        else if (reason === "not_installed" || reason === "not_logged_in") setAi("missing");
        const key = reason === null ? undefined : AI_REASON[reason];
        setError(t("reply.draftFailed", { reason: t(key ?? "reply.reasonAiFailed") }));
      },
    );
  };

  const reset = () => {
    run.current += 1;
    history.current = [];
    setDrafting(false);
    setDraft("");
    setInstruction("");
    setError(null);
  };

  return {
    ai,
    draft,
    setDraft,
    instruction,
    setInstruction,
    drafting,
    error,
    written,
    steps,
    since,
    start,
    reset,
  };
}

/**
 * What the reply answers, in its own words and language: the reporter's report or the inquiry's
 * newest comment, with who wrote it. Read-only; its translation stands below it as a
 * `ReplyTranslated`.
 */
export function ReplyQuote({
  by,
  text,
  lang,
  testId,
}: {
  /** "Report from @lena-k", "Newest comment from @lena-k". */
  readonly by: string | null;
  readonly text: string;
  /** The text's language when known, for the screen reader's voice. */
  readonly lang: TextLang | null;
  readonly testId: string;
}) {
  return (
    <blockquote className="reply-dialog__quote" tabIndex={0} data-testid={testId}>
      {by !== null && <span className="reply-dialog__quote-by">{by}</span>}
      <span className="reply-dialog__quote-text" lang={lang ?? undefined} dir="auto">
        {text}
      </span>
    </blockquote>
  );
}

/** Where the reply goes: the origin issue or pull request with a way to open it, or an address. */
export function ReplyOriginLine({
  label,
  origin,
  mail,
  testId,
  openTestId,
}: {
  readonly label: string;
  readonly origin: ReplyTarget["origin"];
  readonly mail: boolean;
  readonly testId: string;
  readonly openTestId: string;
}) {
  return (
    <div className="reply-dialog__origin" data-testid={testId}>
      <span className="reply-dialog__label">{label}</span>
      <bdi className="reply-dialog__ref" dir={mail ? "ltr" : undefined}>
        {originRef(origin)}
      </bdi>
      {!mail && (
        <Button
          variant="secondary"
          className="reply-dialog__small"
          onClick={() => {
            void openUrl(origin.url).catch(() => undefined);
          }}
          data-testid={openTestId}
        >
          <Icon name="external" />
          {t("reply.openOrigin")}
        </Button>
      )}
    </div>
  );
}

/**
 * The draft, shown once what the AI reads is there: the AI's draft button with its live steps,
 * the text that is sent, its translation into the app language below it when it is written in
 * another one, and the revision.
 */
export function ReplyEditor({
  state,
  consentText,
  locked,
  busy,
  done,
  replyLang,
  onDraft,
  testId,
}: {
  readonly state: ReplyDraftState;
  /** What the consent hands the agent, in the dialog's own words. */
  readonly consentText: string;
  /** Nothing to change: a step runs or the reply is out. */
  readonly locked: boolean;
  readonly busy: boolean;
  /** The reply is out: no revision any more. */
  readonly done: boolean;
  /** The reporter's language, which the AI answers in: the reply's when its text does not tell. */
  readonly replyLang: TextLang | null;
  readonly onDraft: (revise: boolean) => void;
  readonly testId: string;
}) {
  const ids = useId();
  const app = useLanguage();
  const { ai, draft, instruction, drafting } = state;
  const empty = draft.trim() === "";
  const canDraft = ai.state === "ready" && !locked;
  // The editor mounts after the source has loaded. Start once, including after consent,
  // and leave a manual draft alone if the person typed while agent detection was pending.
  const offered = useRef(false);
  useEffect(() => {
    if (offered.current || !canDraft) return;
    offered.current = true;
    if (empty) onDraft(false);
  }, [canDraft, empty, onDraft]);
  const aiNote =
    ai.state === "store"
      ? t("reply.aiStore")
      : ai.state === "missing"
        ? t("reply.aiMissing")
        : null;

  // The reply shows twice when written in another language than the app's (#2368): the
  // original, which is edited, copied and sent, and below it its translation, only to read. The
  // language is guessed offline; it falls back to the reporter's, as the AI answers in it. Typing
  // marks the translation outdated instead of calling the AI on every pause.
  const draftLang = guessLanguage(draft) ?? replyLang;
  const translation = useReplyTranslation(draft, draftLang, app, {
    enabled: ai.state === "ready" && !drafting,
    shown: true,
    followEdits: false,
    written: state.written,
  });
  const translated = translation.needed && !empty && draftLang !== null;

  return (
    <>
      {aiNote !== null && (
        <p className="label-dialog__hint" data-testid={`${testId}-ai-note`}>
          {aiNote}
        </p>
      )}
      {ai.state === "consent" && (
        <div className="reply-dialog__consent" data-testid={`${testId}-consent`}>
          <p className="label-dialog__text">{consentText}</p>
          <Button
            variant="secondary"
            aria-busy={ai.consentBusy}
            onClick={ai.accept}
            data-testid={`${testId}-consent-accept`}
          >
            {t("reply.aiConsentAccept")}
          </Button>
          {ai.consentFailed && (
            <p className="label-dialog__hint label-dialog__hint--error" role="alert">
              {t("reply.aiConsentFailed")}
            </p>
          )}
        </div>
      )}
      {ai.state === "ready" && (
        <div className="reply-dialog__row">
          <Button
            variant={empty ? "primary" : "secondary"}
            busy={drafting}
            disabled={!drafting && !canDraft}
            aria-busy={drafting}
            onClick={() => {
              onDraft(false);
            }}
            data-testid={`${testId}-draft-ai`}
          >
            {t(empty ? "reply.draftAi" : "reply.redraftAi")}
          </Button>
        </div>
      )}
      {ai.state === "ready" && drafting && (
        <InterviewStatus
          steps={state.steps}
          finish
          since={state.since}
          say={replyStepText}
          slowHint={t("reply.slowHint")}
          testId={`${testId}-drafting`}
        />
      )}

      <div className="reply-dialog__draft-head">
        <label className="label-dialog__field" htmlFor={`${ids}-draft`}>
          {translated
            ? t("reply.draftOriginal", { language: formatLanguageName(draftLang) })
            : t("reply.draftLabel")}
        </label>
      </div>
      <textarea
        id={`${ids}-draft`}
        className="input label-dialog__body reply-dialog__draft"
        value={draft}
        lang={translated ? draftLang : undefined}
        placeholder={t("reply.draftPlaceholder")}
        readOnly={locked}
        rows={9}
        onChange={(event) => {
          state.setDraft(event.target.value);
        }}
        data-testid={`${testId}-draft`}
      />
      {translated && (
        <ReplyTranslated
          title={t("reply.draftTranslation", { language: formatLanguageName(app) })}
          lang={app}
          translation={translation}
          hint={t("reply.translationHint")}
          testId={`${testId}-draft-translation`}
        />
      )}
      {ai.state === "ready" && !empty && !done && (
        <form
          className="reply-dialog__row"
          onSubmit={(event) => {
            event.preventDefault();
            if (instruction.trim() !== "") onDraft(true);
          }}
        >
          <label className="visually-hidden" htmlFor={`${ids}-refine`}>
            {t("reply.refineAsk")}
          </label>
          <input
            id={`${ids}-refine`}
            className="input reply-dialog__refine"
            value={instruction}
            placeholder={t("reply.refinePlaceholder")}
            disabled={busy}
            onChange={(event) => {
              state.setInstruction(event.target.value);
            }}
            data-testid={`${testId}-refine`}
          />
          <Button
            variant="secondary"
            type="submit"
            busy={busy}
            disabled={instruction.trim() === ""}
            data-testid={`${testId}-refine-send`}
          >
            {t("reply.refine")}
          </Button>
        </form>
      )}
      {state.error !== null && <ErrorBar message={state.error} testId={`${testId}-draft-error`} />}
    </>
  );
}

/** The confirmation before a reply goes out in public: where, and with which account. */
export function ReplyConfirm({
  url,
  poster,
  text,
  note,
  posting,
  onCancel,
  onPost,
  testId,
}: {
  readonly url: string;
  readonly poster: NonNullable<ReplyTarget["poster"]>;
  readonly text: string;
  /** A line under the facts, as the note on the internal issue. */
  readonly note?: ReactNode;
  readonly posting: boolean;
  readonly onCancel: () => void;
  readonly onPost: () => void;
  readonly testId: string;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const node = ref.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  return (
    <dialog
      ref={ref}
      className="label-dialog reply-confirm"
      aria-labelledby={`${id}-confirm`}
      aria-busy={posting}
      onCancel={(event) => {
        event.preventDefault();
      }}
      data-testid={`${testId}-confirm`}
    >
      <h2 className="label-dialog__title" id={`${id}-confirm`}>
        {t("reply.confirmTitle")}
      </h2>
      <p className="label-dialog__text">{text}</p>
      <dl className="reply-confirm__facts">
        <dt>{t("reply.confirmTarget")}</dt>
        <dd data-testid={`${testId}-confirm-target`}>
          <bdi>{url}</bdi>
        </dd>
        <dt>{t("reply.confirmAccount")}</dt>
        <dd data-testid={`${testId}-confirm-account`}>
          <bdi>
            @{poster.login} ({poster.label})
          </bdi>
        </dd>
      </dl>
      {note}
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={posting}
          onClick={onCancel}
          data-testid={`${testId}-confirm-cancel`}
        >
          {t("reply.cancel")}
        </Button>
        <Button
          variant="primary"
          aria-busy={posting}
          busy={posting}
          onClick={onPost}
          data-testid={`${testId}-confirm-post`}
        >
          {t(posting ? "reply.posting" : "reply.confirmPost")}
        </Button>
      </div>
    </dialog>
  );
}

/** The reply is out: says so, with a way to open it where it was posted. */
export function ReplyPosted({
  url,
  testId,
  children,
}: {
  readonly url: string;
  readonly testId: string;
  readonly children?: ReactNode;
}) {
  return (
    <div className="reply-dialog__done" role="status" data-testid={`${testId}-posted`}>
      <span>{t("reply.posted")}</span>
      <Button
        variant="secondary"
        className="reply-dialog__small"
        onClick={() => {
          void openUrl(url).catch(() => undefined);
        }}
        data-testid={`${testId}-open-posted`}
      >
        <Icon name="external" />
        {t("reply.openPosted")}
      </Button>
      {children}
    </div>
  );
}
