// "Weiterleiten an …" (#704): hands the questions addressed to me on to a trusted person. The
// core posts the new card from my account, marks the old one answered and assigns the issue.

import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  forwardCandidates,
  forwardQuestion,
  type ForwardCandidates,
  type Forwarded,
  type IssueTarget,
} from "../../core/api";
import { track } from "../../core/usage";
import { t, tFor } from "../../i18n";
import { forgeLang } from "../detail/forgeLang";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Picker } from "../../ui/Picker";
import { useCandidates } from "../../state/candidates";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  canForward,
  cleanLogin,
  forwardErrorKey,
  isPerson,
  hideNote,
  noteProblem,
  showNote,
  offered,
} from "./forwardModel";
import "./ForwardDialog.css";

const NO_LOGINS: readonly string[] = [];

export function ForwardDialog({
  target,
  title,
  me,
  onDone,
  onClose,
}: {
  readonly target: IssueTarget;
  readonly title: string;
  /** Login of the connected account (the asked person). */
  readonly me: string | undefined;
  /** Called after a successful forward; the item leaves "Fragen an mich". */
  readonly onDone: (result: Forwarded) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  // The question keeps its own direction inside the sentence: in Arabic an English title
  // otherwise takes its question mark to the wrong end (#337).
  const isolated = `\u2068${title}\u2069`;
  const [loaded, setLoaded] = useState<ForwardCandidates | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [to, setTo] = useState("");
  const [note, setNote] = useState(() => t("questions.forwardNoteDefault"));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<Forwarded | null>(null);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  // The suggested note is posted on the forge: it is in the language on the forge (#980) unless
  // the person already changed it.
  useEffect(() => {
    let active = true;
    void forgeLang(target, title, "").then((language) => {
      if (!active) return;
      const suggested = tFor(language, "questions.forwardNoteDefault");
      setNote((current) => (current === t("questions.forwardNoteDefault") ? suggested : current));
    });
    return () => {
      active = false;
    };
  }, [target, title]);

  useEffect(() => {
    let active = true;
    forwardCandidates(target).then(
      (result) => {
        if (active) setLoaded(result);
      },
      () => {
        // The dialog still works with a typed login; the core checks the trust again.
        if (active) setLoadFailed(true);
      },
    );
    return () => {
      active = false;
    };
  }, [target]);

  // Only people (#943): never the user's own or a worker account, never a forge system account.
  const excluded = loaded?.excluded ?? NO_LOGINS;
  const candidates = loaded === null ? [] : offered(loaded.candidates, me, excluded);
  // Trusted people first (#704), then the repo's people from the forge (#728); the core checks
  // the trust again when sending.
  const trustedKey = candidates.join("\n");
  const trusted = useMemo(
    () =>
      trustedKey === ""
        ? []
        : trustedKey.split("\n").map((value) => ({ value, group: "trusted" as const })),
    [trustedKey],
  );
  const scope = useMemo(
    () => [{ account: target.account, repo: target.repo }],
    [target.account, target.repo],
  );
  const people = useCandidates(scope, "people", trusted);
  const options = people.options.filter((o) => isPerson(o.value, me, excluded));
  const ready = canForward(to, note, me, busy);
  const problem = noteProblem(note);
  // The raw `{from}` token never shows: the line reads with the login put in (#1070).
  const shownLogin = me !== undefined && me !== "" ? me : "login";

  const send = () => {
    const login = cleanLogin(to);
    if (!ready || login === null) return;
    setBusy(true);
    setError(null);
    forwardQuestion(target, login, note).then(
      (result) => {
        setBusy(false);
        // Usage statistics: that a forward happened, never to whom or with which note.
        track({ type: "forward_sent", assigned: result.assigned });
        if (result.assigned) onDone(result);
        else setDone(result);
      },
      (err: unknown) => {
        setBusy(false);
        setError(t(forwardErrorKey(err), { cap: loaded?.cap ?? 10 }));
      },
    );
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };

  if (done !== null) {
    return (
      <dialog
        ref={dialog}
        className="forward-dialog"
        aria-labelledby={`${ids}-title`}
        onCancel={(event) => {
          event.preventDefault();
          onDone(done);
        }}
        onKeyDown={onKeyDown}
        data-testid="forward-dialog"
      >
        <h2 className="forward-dialog__title" id={`${ids}-title`}>
          {t("questions.forwardTitle", { title: isolated })}
        </h2>
        <p className="forward-dialog__text" role="status" data-testid="forward-unassigned">
          {t("questions.forwardUnassigned", { login: done.to })}
        </p>
        <div className="forward-dialog__actions">
          <Button
            variant="primary"
            onClick={() => {
              onDone(done);
            }}
            data-testid="forward-close"
          >
            {t("questions.forwardClose")}
          </Button>
        </div>
      </dialog>
    );
  }

  return (
    <dialog
      ref={dialog}
      className="forward-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-public`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid="forward-dialog"
    >
      <h2 className="forward-dialog__title" id={`${ids}-title`}>
        {t("questions.forwardTitle", { title: isolated })}
      </h2>
      <p className="forward-dialog__hint" id={`${ids}-public`}>
        {t("questions.forwardPublic")}
      </p>
      <label className="forward-dialog__label" htmlFor={`${ids}-login`}>
        {t("questions.forwardLogin")}
      </label>
      <Picker
        id={`${ids}-login`}
        testId="forward-login"
        look="person"
        values={to === "" ? [] : [to]}
        options={options}
        loading={(loaded === null && !loadFailed) || people.loading}
        failed={loadFailed && people.failed}
        notice={people.notice}
        onSearch={people.search}
        searching={people.searching}
        normalize={cleanLogin}
        placeholder={t("picker.placeholderPeople")}
        disabled={busy}
        describedBy={`${ids}-trust`}
        onChange={(next) => {
          setTo(next[0] ?? "");
        }}
      />
      <p className="forward-dialog__hint" id={`${ids}-trust`}>
        {t("questions.forwardTrust", { cap: loaded?.cap ?? 10 })}
      </p>
      <label className="forward-dialog__label" htmlFor={`${ids}-note`}>
        {t("questions.forwardNote")}
      </label>
      <input
        id={`${ids}-note`}
        className="input forward-dialog__input"
        dir="auto"
        value={showNote(note, shownLogin)}
        disabled={busy}
        aria-invalid={problem !== null}
        aria-describedby={`${ids}-note-hint`}
        onChange={(event) => {
          setNote(hideNote(event.target.value, shownLogin));
        }}
        data-testid="forward-note"
      />
      <p className="forward-dialog__hint" id={`${ids}-note-hint`}>
        {problem !== null ? t(problem) : t("questions.forwardNoteHint")}
      </p>
      {error !== null && <ErrorBar message={error} testId="forward-error" />}
      <p className="visually-hidden" role="status">
        {busy ? t("questions.forwardBusy") : ""}
      </p>
      <div className="forward-dialog__actions">
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid="forward-cancel">
          {t("questions.forwardCancel")}
        </Button>
        <Button variant="primary" disabled={!ready} onClick={send} data-testid="forward-send">
          {busy ? t("questions.forwardBusy") : t("questions.forwardSend")}
        </Button>
      </div>
    </dialog>
  );
}
