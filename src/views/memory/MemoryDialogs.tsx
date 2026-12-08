// The memory page's dialogs (#2075): adding or changing an entry (scope, kind, text, pinned) and
// an entry's history with "restore this version". Both send their request through the page, which
// shows the memory the core returns.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import {
  MEMORY_KINDS,
  type MemoryEntry,
  type MemoryKind,
  type MemoryRequest,
  type MemoryScope,
  type MemoryVersion,
} from "../../core/memoryApi";
import { formatDateTime, t, tp, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { KIND_TEXT, PAGE, STATUS_TEXT, tokensText } from "./MemoryParts";
import { estimateTokens, MAX_TEXT_CHARS, scopeKey, scopeLabel, scopeOf } from "./memoryModel";
import "../dashboard/LabelDialog.css";

/** Sends a request; resolves to the refusal's words, or `null` when it was done. */
export type Send = (request: MemoryRequest) => Promise<string | null>;

function useModal() {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  return dialog;
}

/** The request that saves the editor's fields: a new entry, or only what changed. */
export function saveRequest(
  entry: MemoryEntry | null,
  fields: {
    readonly scope: MemoryScope;
    readonly kind: MemoryKind;
    readonly text: string;
    readonly pinned: boolean;
  },
): MemoryRequest | null {
  if (entry === null) return { action: "add", ...fields };
  const changed = {
    ...(scopeKey(fields.scope) === scopeKey(entry.scope) ? {} : { scope: fields.scope }),
    ...(fields.kind === entry.kind ? {} : { kind: fields.kind }),
    ...(fields.text.trim() === entry.text ? {} : { text: fields.text }),
    ...(fields.pinned === entry.pinned ? {} : { pinned: fields.pinned }),
  };
  return Object.keys(changed).length === 0 ? null : { action: "edit", id: entry.id, ...changed };
}

const ID = `${PAGE}-editor`;

export function MemoryEditor({
  entry,
  repos,
  initialScope,
  send,
  onDone,
  onClose,
}: {
  /** The entry changed; `null` adds one. */
  readonly entry: MemoryEntry | null;
  readonly repos: readonly MemoryScope[];
  /** Where a new entry applies at first (the repository the list is filtered to). */
  readonly initialScope: MemoryScope;
  readonly send: Send;
  readonly onDone: (saved: boolean) => void;
  readonly onClose: () => void;
}) {
  const dialog = useModal();
  const ids = useId();
  const [scope, setScope] = useState(() => scopeKey(entry?.scope ?? initialScope));
  const [kind, setKind] = useState<MemoryKind>(entry?.kind ?? "fact");
  const [text, setText] = useState(entry?.text ?? "");
  const [pinned, setPinned] = useState(entry?.pinned ?? false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const chars = Array.from(text.trim()).length;

  const save = () => {
    if (busy) return;
    if (text.trim() === "") {
      setError(t("memory.refusedEmpty"));
      return;
    }
    const request = saveRequest(entry, { scope: scopeOf(scope, repos), kind, text, pinned });
    if (request === null) {
      onDone(false);
      return;
    }
    setBusy(true);
    setError(null);
    void send(request).then((refused) => {
      setBusy(false);
      if (refused === null) onDone(true);
      else setError(refused);
    });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      save();
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };

  return (
    <dialog
      ref={dialog}
      className="label-dialog memory-dialog"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={ID}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {entry === null ? t("memory.editorNew") : t("memory.editorEdit", { id: String(entry.id) })}
      </h2>
      <div className="memory-dialog__pair">
        <label className="label-dialog__field" htmlFor={`${ids}-scope`}>
          {t("memory.fieldScope")}
          <select
            id={`${ids}-scope`}
            className="input"
            value={scope}
            disabled={busy}
            onChange={(event) => {
              setScope(event.target.value);
            }}
            data-testid={`${ID}-scope`}
          >
            <option value="global">{t("memory.scopeGlobal")}</option>
            {repos.map((r) => (
              <option key={scopeKey(r)} value={scopeKey(r)}>
                {scopeLabel(r, repos)}
              </option>
            ))}
          </select>
        </label>
        <label className="label-dialog__field" htmlFor={`${ids}-kind`}>
          {t("memory.fieldKind")}
          <select
            id={`${ids}-kind`}
            className="input"
            value={kind}
            disabled={busy}
            onChange={(event) => {
              setKind(event.target.value as MemoryKind);
            }}
            data-testid={`${ID}-kind`}
          >
            {MEMORY_KINDS.map((k) => (
              <option key={k} value={k}>
                {t(KIND_TEXT[k])}
              </option>
            ))}
          </select>
        </label>
      </div>
      <label className="label-dialog__field" htmlFor={`${ids}-text`}>
        {t("memory.fieldText")}
      </label>
      <textarea
        id={`${ids}-text`}
        className="input label-dialog__body memory-dialog__text"
        value={text}
        rows={6}
        maxLength={MAX_TEXT_CHARS + 200}
        disabled={busy}
        autoFocus
        onChange={(event) => {
          setText(event.target.value);
        }}
        aria-describedby={`${ids}-text-hint ${ids}-text-count`}
        data-testid={`${ID}-text`}
      />
      <p className="label-dialog__hint memory-dialog__hint" id={`${ids}-text-hint`}>
        {t("memory.fieldTextHint")}
      </p>
      <p
        className={`memory-dialog__count${chars > MAX_TEXT_CHARS ? " memory-dialog__count--over" : ""}`}
        id={`${ids}-text-count`}
        data-testid={`${ID}-count`}
      >
        {tokensText(estimateTokens(text))} · {t("memory.chars", { chars, max: MAX_TEXT_CHARS })}
      </p>
      <label className="memory-dialog__check">
        <input
          type="checkbox"
          checked={pinned}
          disabled={busy}
          onChange={(event) => {
            setPinned(event.target.checked);
          }}
          data-testid={`${ID}-pinned`}
        />
        {t("memory.fieldPinned")}
      </label>
      {error !== null && <ErrorBar message={error} testId={`${ID}-error`} />}
      <div className="label-dialog__actions">
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid={`${ID}-cancel`}>
          {t("memory.cancel")}
        </Button>
        <Button variant="primary" busy={busy} onClick={save} data-testid={`${ID}-save`}>
          {t("memory.save")}
        </Button>
      </div>
    </dialog>
  );
}

const CHANGE_TEXT: Readonly<Record<MemoryVersion["change"], MessageKey>> = {
  created: "memory.changeCreated",
  edited: "memory.changeEdited",
  approved: "memory.changeApproved",
  archived: "memory.changeArchived",
  restored: "memory.changeRestored",
  reverted: "memory.changeReverted",
  confirmed: "memory.changeConfirmed",
  disputed: "memory.changeDisputed",
};

const BY_TEXT: Readonly<Record<MemoryVersion["origin"], MessageKey>> = {
  human: "memory.byHuman",
  worker: "memory.byWorker",
  optimization: "memory.byOptimization",
};

/** The versions of an entry, newest first; the current one is the first. */
export function HistoryList({
  versions,
  repos,
  busy,
  onRevert,
}: {
  readonly versions: readonly MemoryVersion[];
  readonly repos: readonly MemoryScope[];
  readonly busy: boolean;
  readonly onRevert: (version: number) => void;
}) {
  return (
    <ol className="memory-history" data-testid={`${PAGE}-history-list`}>
      {versions.map((v, i) => (
        <li
          key={v.version}
          className="memory-history__item"
          data-testid={`${PAGE}-version-${String(v.version)}`}
        >
          <p className="memory-history__head">
            <span className="memory-history__title">
              {t("memory.versionTitle", {
                version: v.version,
                change: t(CHANGE_TEXT[v.change]),
                by: t(BY_TEXT[v.origin]),
              })}
            </span>
            <span className="memory-entry__tokens">
              {(() => {
                const ms = Date.parse(v.at);
                return Number.isNaN(ms) ? v.at : formatDateTime(ms);
              })()}
            </span>
          </p>
          <p className="memory-history__chips">
            <Chip tone="outline">{t(KIND_TEXT[v.kind])}</Chip>
            <Chip tone="neutral">{scopeLabel(v.scope, repos)}</Chip>
            {v.status !== "active" && <Chip tone="stale">{t(STATUS_TEXT[v.status])}</Chip>}
            {v.pinned && <Chip tone="selected">{t("memory.pinned")}</Chip>}
          </p>
          <p className="memory-entry__text">{v.text}</p>
          {v.note !== null && <p className="memory-entry__note">{v.note}</p>}
          {i === 0 ? (
            <p className="memory-history__current">{t("memory.versionCurrent")}</p>
          ) : (
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                onRevert(v.version);
              }}
              data-testid={`${PAGE}-version-${String(v.version)}-revert`}
            >
              {t("memory.revert")}
            </Button>
          )}
        </li>
      ))}
    </ol>
  );
}

export function MemoryHistory({
  entry,
  versions,
  repos,
  send,
  onClose,
}: {
  readonly entry: MemoryEntry;
  readonly versions: readonly MemoryVersion[] | null;
  readonly repos: readonly MemoryScope[];
  readonly send: Send;
  readonly onClose: () => void;
}) {
  const dialog = useModal();
  const ids = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  return (
    <dialog
      ref={dialog}
      className="label-dialog memory-dialog memory-dialog--history"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      data-testid={`${PAGE}-history`}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("memory.historyTitle", { id: String(entry.id) })}
      </h2>
      <p className="label-dialog__hint">
        {versions === null ? t("memory.loading") : tp("memory.versions", versions.length)}
      </p>
      {versions !== null && (
        <div className="memory-dialog__scroll">
          <HistoryList
            versions={versions}
            repos={repos}
            busy={busy}
            onRevert={(version) => {
              setBusy(true);
              setError(null);
              void send({ action: "revert", id: entry.id, version }).then((refused) => {
                setBusy(false);
                setError(refused);
              });
            }}
          />
        </div>
      )}
      {error !== null && <ErrorBar message={error} testId={`${PAGE}-history-error`} />}
      <div className="label-dialog__actions">
        <Button
          variant="primary"
          busy={busy}
          onClick={onClose}
          autoFocus
          data-testid={`${PAGE}-history-close`}
        >
          {t("memory.close")}
        </Button>
      </div>
    </dialog>
  );
}
