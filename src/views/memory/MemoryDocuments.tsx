// Reference documents on the memory page (internal-notes): the person's own definitions
// and standards with title, summary, aliases and full text. Every AI step gets their glossary and
// the full text of those its task names. Here: the list, the editor (pasted text or a picked file:
// text, Markdown or a PDF's text), the flag on entries that only point to a file this computer
// cannot read ("Target not readable – take the content over?") and the one-time scan of the
// instruction files, whose proposals the person confirms one by one. A document can be a folder
// (its index and, when a task names one, a file's text), and "Find proposals" lists the files and
// folders the instruction files lead to and the agents' installed skills, each with its chain of
// references, to take over or dismiss. A folder is taken without what looks like a secret; the
// document lists what it left out. Every change goes through `gitoodo_core::memory::page`.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import {
  memory,
  MAX_DOC_SUMMARY_CHARS,
  MAX_DOC_TITLE_CHARS,
  MAX_DOCUMENT_CHARS,
  type AdoptedDocument,
  type DiscoveredProposal,
  type MemoryDocument,
  type MemoryDocumentInput,
  type MemoryEntry,
  type MemoryPointer,
  type MemoryRequest,
  type ScanProblem,
  type ScanProposal,
} from "../../core/memoryApi";
import { formatBytes, formatCount, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Chip } from "../../ui/Chip";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { SectionHeader } from "../../ui/SectionHeader";
import { showModalWithOpener } from "../../ui/modalDialog";
import { PAGE, tokensText } from "./MemoryParts";
import { estimateTokens, leftOutFiles, refusalText, SECRET_KINDS } from "./memoryModel";

/** Sends a request; resolves to the refusal's words, or `null` when it was done. */
type Send = (request: MemoryRequest) => Promise<string | null>;

const ID = `${PAGE}-documents`;

/** The aliases typed in one field: split at commas and line breaks, trimmed, each once. */
export function parseAliases(text: string): string[] {
  const out: string[] = [];
  for (const part of text.split(/[,\n]/u)) {
    const alias = part.trim().replace(/\s+/gu, " ");
    if (alias !== "" && !out.some((a) => a.toLowerCase() === alias.toLowerCase())) out.push(alias);
  }
  return out;
}

/** How a picked file is read: as text, as a PDF (its text, read in the core), or not at all. */
export function fileKind(file: {
  readonly name: string;
  readonly type: string;
}): "text" | "pdf" | null {
  const name = file.name.toLowerCase();
  if (file.type === "application/pdf" || name.endsWith(".pdf")) return "pdf";
  if (file.type.startsWith("text/") || /\.(md|markdown|txt|text|rst|adoc|org)$/u.test(name)) {
    return "text";
  }
  return null;
}

/** A title from a file name: without the extension, dashes and underscores as spaces. */
export function titleFromFileName(name: string): string {
  const base = name
    .replace(/\.[^.]+$/u, "")
    .replace(/[-_]+/gu, " ")
    .trim();
  return base.slice(0, MAX_DOC_TITLE_CHARS);
}

/** The first line of a text that reads as a sentence: a summary to start from. */
export function firstLine(text: string): string {
  for (const raw of text.split("\n")) {
    const line = raw.replace(/^#+\s*/u, "").trim();
    if (line !== "") return line.slice(0, MAX_DOC_SUMMARY_CHARS);
  }
  return "";
}

/** Bytes as base64, in slices so a large file does not overflow the call stack. */
export function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

/** The chain of references that led to a proposal, as one line. */
export function chainText(chain: readonly string[]): string {
  return chain.join(" → ");
}

/** A size on disk in the current language. */
export function sizeText(bytes: number): string {
  return formatBytes(bytes);
}

/** The readable files of a folder document. */
export function folderFileCount(doc: MemoryDocument): number {
  return (doc.files ?? []).filter((f) => f.skipped === undefined).length;
}

/** The flag of a pointer entry: the entry and the file it cannot read. */
export interface PointerFlag {
  readonly entry: MemoryEntry;
  readonly target: string;
}

/** The pointer entries of `pointers` that are still in `entries`, in the list's order. */
export function pointerFlags(
  entries: readonly MemoryEntry[],
  pointers: readonly MemoryPointer[],
): PointerFlag[] {
  return entries.flatMap((entry) => {
    const p = pointers.find((x) => x.id === entry.id);
    return p === undefined ? [] : [{ entry, target: p.target }];
  });
}

/** What the editor opens with. */
export interface DocumentDraft {
  /** The document changed; absent: a new one. */
  readonly id?: number;
  readonly input: MemoryDocumentInput;
  /** A pointer entry the new document takes the place of. */
  readonly replaces?: number;
  /** A folder document: its text is the index, kept by the core. */
  readonly folder?: boolean;
}

export function draftOf(doc: MemoryDocument): DocumentDraft {
  return {
    id: doc.id,
    input: {
      title: doc.title,
      summary: doc.summary,
      aliases: doc.aliases,
      text: doc.text,
      source: doc.source,
    },
    ...(doc.folder === undefined || doc.folder === null ? {} : { folder: true }),
  };
}

function draftOfProposal(p: ScanProposal): DocumentDraft {
  return {
    input: {
      title: p.title,
      summary: p.summary,
      aliases: p.aliases,
      text: p.text,
      source: p.source,
    },
  };
}

function useModal() {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  return dialog;
}

export function DocumentEditor({
  draft,
  send,
  onDone,
  onClose,
}: {
  readonly draft: DocumentDraft;
  readonly send: Send;
  readonly onDone: (title: string) => void;
  readonly onClose: () => void;
}) {
  const dialog = useModal();
  const ids = useId();
  const [title, setTitle] = useState(draft.input.title);
  const [summary, setSummary] = useState(draft.input.summary);
  const [aliases, setAliases] = useState(draft.input.aliases.join(", "));
  const [text, setText] = useState(draft.input.text);
  const [source, setSource] = useState(draft.input.source ?? null);
  const [busy, setBusy] = useState(false);
  const [reading, setReading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const chars = Array.from(text.trim()).length;

  /** Fills the fields from a picked file; empty fields only, the text always. */
  const takeFile = async (file: File) => {
    const kind = fileKind(file);
    if (kind === null) {
      setError(t("knowledge.fileUnreadable"));
      return;
    }
    setReading(true);
    setError(null);
    try {
      let content: string;
      if (kind === "pdf") {
        const data = toBase64(new Uint8Array(await file.arrayBuffer()));
        const reply = await memory({ action: "read_pdf", data });
        if (reply.refused !== null || reply.extracted === undefined) {
          setError(
            reply.refused === null ? t("knowledge.fileUnreadable") : refusalText(reply.refused),
          );
          return;
        }
        content = reply.extracted;
      } else {
        content = await file.text();
      }
      setText(content);
      setSource(file.name);
      if (title.trim() === "") setTitle(titleFromFileName(file.name));
      if (summary.trim() === "") setSummary(firstLine(content));
    } catch {
      setError(t("knowledge.fileUnreadable"));
    } finally {
      setReading(false);
    }
  };

  const save = () => {
    if (busy || reading) return;
    const request: MemoryRequest = {
      action: "save_document",
      ...(draft.id === undefined ? {} : { id: draft.id }),
      ...(draft.replaces === undefined ? {} : { replaces: draft.replaces }),
      document: { title, summary, aliases: parseAliases(aliases), text, source },
    };
    setBusy(true);
    setError(null);
    void send(request).then((refused) => {
      setBusy(false);
      if (refused === null) onDone(title.trim());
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

  const locked = busy || reading;
  return (
    <dialog
      ref={dialog}
      className="label-dialog memory-dialog memory-dialog--document"
      aria-labelledby={`${ids}-title`}
      aria-busy={locked}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={`${ID}-editor`}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {draft.id === undefined ? t("knowledge.editorNew") : t("knowledge.editorEdit")}
      </h2>
      <label className="label-dialog__field" htmlFor={`${ids}-name`}>
        {t("knowledge.fieldTitle")}
      </label>
      <input
        id={`${ids}-name`}
        className="input"
        value={title}
        maxLength={MAX_DOC_TITLE_CHARS + 20}
        disabled={locked}
        autoFocus
        onChange={(event) => {
          setTitle(event.target.value);
        }}
        data-testid={`${ID}-editor-title`}
      />
      <label className="label-dialog__field" htmlFor={`${ids}-summary`}>
        {t("knowledge.fieldSummary")}
      </label>
      <input
        id={`${ids}-summary`}
        className="input"
        value={summary}
        maxLength={MAX_DOC_SUMMARY_CHARS + 50}
        disabled={locked}
        onChange={(event) => {
          setSummary(event.target.value);
        }}
        data-testid={`${ID}-editor-summary`}
      />
      <label className="label-dialog__field" htmlFor={`${ids}-aliases`}>
        {t("knowledge.fieldAliases")}
      </label>
      <input
        id={`${ids}-aliases`}
        className="input"
        value={aliases}
        disabled={locked}
        onChange={(event) => {
          setAliases(event.target.value);
        }}
        aria-describedby={`${ids}-aliases-hint`}
        data-testid={`${ID}-editor-aliases`}
      />
      <p className="label-dialog__hint memory-dialog__hint" id={`${ids}-aliases-hint`}>
        {t("knowledge.fieldAliasesHint")}
      </p>
      {draft.folder === true ? (
        <>
          <p className="label-dialog__field memory-document__index-label" id={`${ids}-index-label`}>
            {t("knowledge.folderIndex")}
          </p>
          <pre
            className="memory-document__index"
            aria-labelledby={`${ids}-index-label`}
            aria-describedby={`${ids}-index-hint`}
            data-testid={`${ID}-editor-index`}
          >
            {text}
          </pre>
          <p className="label-dialog__hint memory-dialog__hint" id={`${ids}-index-hint`}>
            {t("knowledge.folderEditorHint", { source: source ?? "" })}
          </p>
        </>
      ) : (
        <>
          <div className="memory-document__text-head">
            <label className="label-dialog__field" htmlFor={`${ids}-text`}>
              {t("knowledge.fieldText")}
            </label>
            <label className="button button--secondary memory-document__file">
              <Icon name="plus" />
              {reading ? t("knowledge.reading") : t("knowledge.pickFile")}
              <input
                type="file"
                className="memory-document__file-input"
                accept=".md,.markdown,.txt,.text,.rst,.adoc,.org,.pdf,text/*,application/pdf"
                disabled={locked}
                onChange={(event) => {
                  const file = event.target.files?.[0];
                  event.target.value = "";
                  if (file !== undefined) void takeFile(file);
                }}
                data-testid={`${ID}-editor-file`}
              />
            </label>
          </div>
          <textarea
            id={`${ids}-text`}
            className="input label-dialog__body memory-dialog__text memory-document__body"
            value={text}
            rows={10}
            disabled={locked}
            onChange={(event) => {
              setText(event.target.value);
            }}
            aria-describedby={`${ids}-text-hint ${ids}-text-count`}
            data-testid={`${ID}-editor-text`}
          />
          <p className="label-dialog__hint memory-dialog__hint" id={`${ids}-text-hint`}>
            {t("knowledge.fieldTextHint")}
            {source !== null && source !== "" && <> {t("knowledge.source", { source })}</>}
          </p>
          <p
            className={`memory-dialog__count${chars > MAX_DOCUMENT_CHARS ? " memory-dialog__count--over" : ""}`}
            id={`${ids}-text-count`}
            data-testid={`${ID}-editor-count`}
          >
            {tokensText(estimateTokens(text))} ·{" "}
            {t("memory.chars", {
              chars: formatCount(chars),
              max: formatCount(MAX_DOCUMENT_CHARS),
            })}
          </p>
        </>
      )}
      {error !== null && <ErrorBar message={error} testId={`${ID}-editor-error`} />}
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={onClose}
          data-testid={`${ID}-editor-cancel`}
        >
          {t("memory.cancel")}
        </Button>
        <Button
          variant="primary"
          busy={busy}
          disabled={reading}
          onClick={save}
          data-testid={`${ID}-editor-save`}
        >
          {t("memory.save")}
        </Button>
      </div>
    </dialog>
  );
}

function DocumentRow({
  doc,
  busy,
  confirming,
  onEdit,
  onStatus,
  onAskDelete,
  onCancelDelete,
  onDelete,
}: {
  readonly doc: MemoryDocument;
  readonly busy: boolean;
  readonly confirming: boolean;
  readonly onEdit: () => void;
  readonly onStatus: (active: boolean) => void;
  readonly onAskDelete: () => void;
  readonly onCancelDelete: () => void;
  readonly onDelete: () => void;
}) {
  const testId = `${ID}-${String(doc.id)}`;
  const label = t("knowledge.documentLabel", { title: doc.title });
  const archived = doc.status === "archived";
  const folder = doc.folder !== undefined && doc.folder !== null;
  const leftOut = leftOutFiles(doc.files);
  return (
    <li className="memory-entry memory-document" data-testid={testId} data-status={doc.status}>
      <div className="memory-entry__head">
        <span className="memory-document__title">{doc.title}</span>
        {folder && (
          <Chip tone="neutral" data-testid={`${testId}-folder`}>
            {t("knowledge.folder")}
          </Chip>
        )}
        {archived && <Chip tone="stale">{t("knowledge.archived")}</Chip>}
        <span className="memory-entry__tokens" data-testid={`${testId}-tokens`}>
          {tokensText(doc.tokens)}
        </span>
      </div>
      <p className="memory-entry__text">{doc.summary}</p>
      {doc.aliases.length > 0 && (
        <p className="memory-entry__meta" data-testid={`${testId}-aliases`}>
          {t("knowledge.aliases", { aliases: doc.aliases.join(", ") })}
        </p>
      )}
      <p className="memory-entry__meta">
        {[
          doc.use_count > 0
            ? t("knowledge.used", { count: String(doc.use_count) })
            : t("knowledge.neverUsed"),
          doc.source === null ? null : t("knowledge.source", { source: doc.source }),
          folder ? t("knowledge.folderFiles", { count: formatCount(folderFileCount(doc)) }) : null,
        ]
          .filter((part) => part !== null)
          .join(" · ")}
      </p>
      {leftOut.length > 0 && (
        <p
          className="memory-entry__meta memory-document__left-out"
          data-testid={`${testId}-left-out`}
        >
          {t("knowledge.leftOut", { files: leftOut.join(", ") })}
        </p>
      )}
      {confirming ? (
        <div className="memory-entry__actions" role="group" aria-label={label}>
          <p className="memory-entry__confirm">{t("knowledge.deleteAsk")}</p>
          <Button
            variant="secondary"
            busy={busy}
            onClick={onCancelDelete}
            autoFocus
            data-testid={`${testId}-keep`}
          >
            {t("knowledge.deleteKeep")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={onDelete}
            data-testid={`${testId}-delete-confirm`}
          >
            {t("knowledge.delete")}
          </Button>
        </div>
      ) : (
        <div className="memory-entry__actions" role="group" aria-label={label}>
          <Button variant="secondary" busy={busy} onClick={onEdit} data-testid={`${testId}-edit`}>
            {t("knowledge.edit")}
          </Button>
          <Button
            variant="secondary"
            busy={busy}
            onClick={() => {
              onStatus(archived);
            }}
            data-testid={`${testId}-${archived ? "restore" : "archive"}`}
          >
            {archived ? t("knowledge.restore") : t("knowledge.archive")}
          </Button>
          {archived && (
            <Button
              variant="secondary"
              busy={busy}
              onClick={onAskDelete}
              data-testid={`${testId}-delete`}
            >
              {t("knowledge.delete")}
            </Button>
          )}
        </div>
      )}
    </li>
  );
}

/** The flag on an entry that only points to a file this computer cannot read. */
export function PointerFlagRow({
  flag,
  busy,
  onTake,
}: {
  readonly flag: PointerFlag;
  readonly busy: boolean;
  readonly onTake: () => void;
}) {
  const testId = `${ID}-pointer-${String(flag.entry.id)}`;
  return (
    <li className="memory-entry memory-entry--waiting" data-testid={testId}>
      <div className="memory-entry__head">
        <span className="memory-entry__id">#{flag.entry.id}</span>
        <Chip tone="waiting" className="memory-pointer__flag" data-testid={`${testId}-flag`}>
          {t("knowledge.pointerFlag")}
        </Chip>
      </div>
      <p className="memory-entry__text">{flag.entry.text}</p>
      <p className="memory-entry__meta">{t("knowledge.pointerHint", { target: flag.target })}</p>
      <div className="memory-entry__actions">
        <Button variant="primary" busy={busy} onClick={onTake} data-testid={`${testId}-take`}>
          {t("knowledge.pointerTake")}
        </Button>
      </div>
    </li>
  );
}

/** Why a proposal cannot be taken over as it is, in words; `null` when it can. */
function problemText(p: { readonly problem: ScanProblem | null }): string | null {
  if (p.problem === null) return null;
  if (p.problem.code === "too_long") {
    return t("knowledge.scanTooLong", {
      chars: formatCount(p.problem.chars),
      max: formatCount(p.problem.max),
    });
  }
  return t("knowledge.scanSecret", {
    kind: t(SECRET_KINDS[p.problem.kind] ?? "memory.secretRandomString"),
  });
}

function ProposalRow({
  proposal,
  busy,
  onTake,
  onSkip,
}: {
  readonly proposal: ScanProposal;
  readonly busy: boolean;
  readonly onTake: () => void;
  readonly onSkip: () => void;
}) {
  const testId = `${ID}-proposal-${proposal.source.replace(/[^a-z0-9]+/giu, "-")}`;
  const problem = problemText(proposal);
  const secret = proposal.problem?.code === "secret";
  return (
    <li className="memory-entry" data-testid={testId}>
      <div className="memory-entry__head">
        <span className="memory-document__title">{proposal.title}</span>
        {proposal.known && <Chip tone="neutral">{t("knowledge.scanKnown")}</Chip>}
        <span className="memory-entry__tokens">{tokensText(proposal.tokens)}</span>
      </div>
      <p className="memory-entry__meta">
        {proposal.found_as === "instructions"
          ? t("knowledge.scanFoundInstructions", { source: proposal.source })
          : t("knowledge.scanFoundReferenced", { source: proposal.source })}
      </p>
      {proposal.summary !== "" && <p className="memory-entry__text">{proposal.summary}</p>}
      {problem !== null && (
        <p className="memory-entry__note" data-testid={`${testId}-problem`}>
          {problem}
        </p>
      )}
      <div className="memory-entry__actions">
        {!secret && (
          <Button variant="primary" busy={busy} onClick={onTake} data-testid={`${testId}-take`}>
            {t("knowledge.scanTake")}
          </Button>
        )}
        <Button variant="secondary" busy={busy} onClick={onSkip} data-testid={`${testId}-skip`}>
          {t("knowledge.scanSkip")}
        </Button>
      </div>
    </li>
  );
}

/** One discovered file or folder: what it is, the chain that led to it, take over or dismiss. */
export function DiscoveredRow({
  proposal,
  busy,
  onAdopt,
  onDismiss,
}: {
  readonly proposal: DiscoveredProposal;
  readonly busy: boolean;
  readonly onAdopt: (title: string, aliases: string[]) => void;
  readonly onDismiss: () => void;
}) {
  const ids = useId();
  const testId = `${ID}-found-${proposal.path.replace(/[^a-z0-9]+/giu, "-")}`;
  const [open, setOpen] = useState(false);
  const [title, setTitle] = useState(proposal.title);
  const [aliases, setAliases] = useState("");
  const problem =
    proposal.problem?.code === "too_long"
      ? t("knowledge.discoverTooLong", {
          chars: formatCount(proposal.problem.chars),
          max: formatCount(proposal.problem.max),
        })
      : problemText(proposal);
  const folder = proposal.kind === "folder";
  // The chain ends with the proposal itself, already shown as its path.
  const via =
    proposal.chain.at(-1) === proposal.path ? proposal.chain.slice(0, -1) : proposal.chain;
  return (
    <li className="memory-entry memory-found" data-testid={testId} data-kind={proposal.kind}>
      <div className="memory-entry__head">
        <span className="memory-document__title">{proposal.title}</span>
        <Chip tone="neutral">{folder ? t("knowledge.folder") : t("knowledge.discoverFile")}</Chip>
        {proposal.skill === true && (
          <Chip tone="neutral" data-testid={`${testId}-skill`}>
            {t("knowledge.discoverSkill")}
          </Chip>
        )}
        <span className="memory-entry__tokens">
          {folder
            ? `${t("knowledge.folderFiles", { count: formatCount(proposal.files) })} · ${sizeText(proposal.size)}`
            : sizeText(proposal.size)}
        </span>
      </div>
      <p className="memory-entry__text memory-found__path">{proposal.path}</p>
      <p className="memory-entry__meta memory-found__chain" data-testid={`${testId}-chain`}>
        {t("knowledge.discoverVia", { chain: chainText(via) })}
      </p>
      {problem !== null && (
        <p className="memory-entry__note" data-testid={`${testId}-problem`}>
          {problem}
        </p>
      )}
      {open ? (
        <div className="memory-found__confirm">
          <label className="label-dialog__field" htmlFor={`${ids}-title`}>
            {t("knowledge.fieldTitle")}
          </label>
          <input
            id={`${ids}-title`}
            className="input"
            value={title}
            maxLength={MAX_DOC_TITLE_CHARS + 20}
            disabled={busy}
            autoFocus
            onChange={(event) => {
              setTitle(event.target.value);
            }}
            data-testid={`${testId}-title`}
          />
          <label className="label-dialog__field" htmlFor={`${ids}-aliases`}>
            {t("knowledge.fieldAliases")}
          </label>
          <input
            id={`${ids}-aliases`}
            className="input"
            value={aliases}
            disabled={busy}
            onChange={(event) => {
              setAliases(event.target.value);
            }}
            aria-describedby={`${ids}-aliases-hint`}
            data-testid={`${testId}-aliases`}
          />
          <p className="label-dialog__hint memory-dialog__hint" id={`${ids}-aliases-hint`}>
            {t("knowledge.fieldAliasesHint")}
          </p>
          <div className="memory-entry__actions">
            <Button
              variant="primary"
              busy={busy}
              onClick={() => {
                onAdopt(title, parseAliases(aliases));
              }}
              data-testid={`${testId}-confirm`}
            >
              {t("knowledge.discoverConfirm")}
            </Button>
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                setOpen(false);
              }}
              data-testid={`${testId}-cancel`}
            >
              {t("knowledge.discoverCancel")}
            </Button>
          </div>
        </div>
      ) : (
        <div className="memory-entry__actions">
          {problem === null && (
            <Button
              variant="primary"
              busy={busy}
              onClick={() => {
                setOpen(true);
              }}
              data-testid={`${testId}-take`}
            >
              {t("knowledge.discoverTake")}
            </Button>
          )}
          <Button
            variant="secondary"
            busy={busy}
            onClick={onDismiss}
            data-testid={`${testId}-dismiss`}
          >
            {t("knowledge.discoverDismiss")}
          </Button>
        </div>
      )}
    </li>
  );
}

/** What the documents section's `send` gives back. */
interface FullReply {
  readonly refused: string | null;
  readonly proposals?: readonly ScanProposal[];
  readonly discovered?: readonly DiscoveredProposal[];
  /** The document an `adopt` added, with what it left out. */
  readonly adopted?: AdoptedDocument;
  /** Subfolders to pick instead of a folder refused as too broad. */
  readonly choices?: readonly string[];
}

/** The note after an `adopt`: what was taken over and what of it was left out unread. */
export function adoptedNote(adopted: AdoptedDocument | undefined, fallback: string): string {
  if (adopted === undefined) return t("knowledge.discoverAdded", { title: fallback });
  return adopted.left_out.length === 0
    ? t("knowledge.discoverAdded", { title: adopted.title })
    : t("knowledge.addedLeftOut", { title: adopted.title, files: adopted.left_out.join(", ") });
}

/**
 * "Find proposals": the discovered files and folders, each taken over with a confirmed title and
 * aliases or dismissed for good, and a path the person types in themselves.
 */
export function DiscoverPanel({
  found,
  busy,
  send,
  onList,
  onClose,
}: {
  readonly found: readonly DiscoveredProposal[];
  readonly busy: boolean;
  readonly send: (request: MemoryRequest) => Promise<FullReply>;
  readonly onList: (found: readonly DiscoveredProposal[]) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [path, setPath] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [choices, setChoices] = useState<readonly string[]>([]);
  const [note, setNote] = useState("");

  const run = (
    request: MemoryRequest,
    done: string | ((reply: FullReply) => string),
    then?: () => void,
  ) => {
    setWorking(true);
    setError(null);
    setChoices([]);
    setNote("");
    void send(request).then((reply) => {
      setWorking(false);
      if (reply.refused !== null) {
        setError(reply.refused);
        setChoices(reply.choices ?? []);
        return;
      }
      if (reply.discovered !== undefined) onList(reply.discovered);
      setNote(typeof done === "string" ? done : done(reply));
      then?.();
    });
  };
  const adoptPath = (typed: string, then?: () => void) => {
    run({ action: "adopt", path: typed }, (reply) => adoptedNote(reply.adopted, typed), then);
  };
  const locked = busy || working;
  return (
    <div className="memory-scan" data-testid={`${ID}-found`} aria-busy={working}>
      <p className="memory-scan__title">{t("knowledge.discoverTitle")}</p>
      <p className="memory-entry__meta">{t("knowledge.discoverHint")}</p>
      {found.length === 0 ? (
        <p className="memory-entry__meta" data-testid={`${ID}-found-none`}>
          {t("knowledge.discoverNone")}
        </p>
      ) : (
        <ul className="memory-list">
          {found.map((p) => (
            <DiscoveredRow
              key={p.path}
              proposal={p}
              busy={locked}
              onAdopt={(title, aliases) => {
                run({ action: "adopt", path: p.path, title, aliases }, (reply) =>
                  adoptedNote(reply.adopted, title.trim() === "" ? p.title : title.trim()),
                );
              }}
              onDismiss={() => {
                run({ action: "dismiss", path: p.path }, t("knowledge.discoverDismissed"));
              }}
            />
          ))}
        </ul>
      )}
      <form
        className="memory-found__add"
        onSubmit={(event) => {
          event.preventDefault();
          const typed = path.trim();
          if (typed === "" || locked) return;
          adoptPath(typed, () => {
            setPath("");
          });
        }}
      >
        <label className="label-dialog__field" htmlFor={`${ids}-path`}>
          {t("knowledge.addPath")}
        </label>
        <div className="memory-found__add-row">
          <input
            id={`${ids}-path`}
            className="input"
            value={path}
            placeholder={t("knowledge.addPathHint")}
            disabled={locked}
            onChange={(event) => {
              setPath(event.target.value);
            }}
            data-testid={`${ID}-add-path`}
          />
          <Button
            type="submit"
            variant="secondary"
            busy={locked}
            disabled={path.trim() === ""}
            data-testid={`${ID}-add-path-submit`}
          >
            {t("knowledge.addPathButton")}
          </Button>
        </div>
      </form>
      {error !== null && <ErrorBar message={error} testId={`${ID}-found-error`} />}
      {choices.length > 0 && (
        <div className="memory-found__choices" data-testid={`${ID}-found-choices`}>
          <p className="memory-entry__meta" id={`${ids}-choices`}>
            {t("knowledge.choicesTitle")}
          </p>
          <div
            className="memory-found__choice-list"
            role="group"
            aria-labelledby={`${ids}-choices`}
          >
            {choices.map((choice) => (
              <Button
                key={choice}
                variant="secondary"
                busy={locked}
                aria-label={t("knowledge.choiceAdd", { path: choice })}
                onClick={() => {
                  adoptPath(choice);
                }}
                data-testid={`${ID}-found-choice-${choice.replace(/[^a-z0-9]+/giu, "-")}`}
              >
                <span className="memory-found__choice-path">{choice}</span>
              </Button>
            ))}
          </div>
        </div>
      )}
      <p className="memory-entry__meta" role="status" data-testid={`${ID}-found-status`}>
        {note}
      </p>
      <div className="memory-entry__actions">
        <Button
          variant="secondary"
          busy={locked}
          onClick={onClose}
          data-testid={`${ID}-found-close`}
        >
          {t("knowledge.discoverClose")}
        </Button>
      </div>
    </div>
  );
}

/**
 * The documents section: the one-time scan offer and its proposals, the pointer flags, and the
 * documents. `act` sends a change and reports it in the page's status line; `onEdit` opens the
 * editor.
 */
export function DocumentsSection({
  documents,
  flags,
  scanOffered,
  busy,
  act,
  send,
  onEdit,
}: {
  readonly documents: readonly MemoryDocument[];
  readonly flags: readonly PointerFlag[];
  readonly scanOffered: boolean;
  readonly busy: boolean;
  readonly act: (request: MemoryRequest, done: string) => void;
  readonly send: (request: MemoryRequest) => Promise<FullReply>;
  readonly onEdit: (draft: DocumentDraft, then?: () => void) => void;
}) {
  const [confirming, setConfirming] = useState<number | null>(null);
  const [found, setFound] = useState<readonly DiscoveredProposal[] | null>(null);
  const [finding, setFinding] = useState(false);
  const [findError, setFindError] = useState<string | null>(null);

  const find = () => {
    setFinding(true);
    setFindError(null);
    void send({ action: "discover" }).then((reply) => {
      setFinding(false);
      if (reply.refused !== null) setFindError(reply.refused);
      else setFound(reply.discovered ?? []);
    });
  };
  const [proposals, setProposals] = useState<readonly ScanProposal[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);

  const scan = () => {
    setScanning(true);
    setScanError(null);
    void send({ action: "scan" }).then((reply) => {
      setScanning(false);
      if (reply.refused !== null) setScanError(reply.refused);
      else setProposals(reply.proposals ?? []);
    });
  };
  const finishScan = () => {
    setProposals(null);
    act({ action: "scan_done" }, "");
  };
  const drop = (source: string) => {
    setProposals((list) => (list === null ? list : list.filter((p) => p.source !== source)));
  };

  return (
    <section className="settings-section" aria-labelledby={`${ID}-title`} data-testid={ID}>
      <SectionHeader title={t("knowledge.title")} id={`${ID}-title`} />
      <p className="memory-hint">{t("knowledge.hint")}</p>
      <div className="memory-toolbar">
        <Button
          variant="primary"
          busy={busy}
          onClick={() => {
            onEdit({ input: { title: "", summary: "", aliases: [], text: "" } });
          }}
          data-testid={`${ID}-new`}
        >
          <Icon name="plus" />
          {t("knowledge.newDocument")}
        </Button>
        <Button
          variant="secondary"
          busy={busy || finding}
          onClick={find}
          aria-expanded={found !== null}
          data-testid={`${ID}-discover`}
        >
          {t("knowledge.discover")}
        </Button>
      </div>
      {findError !== null && <ErrorBar message={findError} testId={`${ID}-discover-error`} />}
      {found !== null && (
        <DiscoverPanel
          found={found}
          busy={busy}
          send={send}
          onList={setFound}
          onClose={() => {
            setFound(null);
          }}
        />
      )}
      {scanOffered && proposals === null && (
        <div className="memory-scan" data-testid={`${ID}-scan`}>
          <p className="memory-scan__title">{t("knowledge.scanTitle")}</p>
          <p className="memory-entry__meta">{t("knowledge.scanHint")}</p>
          <div className="memory-entry__actions">
            <Button
              variant="primary"
              busy={busy || scanning}
              onClick={scan}
              data-testid={`${ID}-scan-start`}
            >
              {t("knowledge.scanStart")}
            </Button>
            <Button
              variant="secondary"
              busy={busy || scanning}
              onClick={finishScan}
              data-testid={`${ID}-scan-dismiss`}
            >
              {t("knowledge.scanDismiss")}
            </Button>
          </div>
          {scanError !== null && <ErrorBar message={scanError} testId={`${ID}-scan-error`} />}
        </div>
      )}
      {proposals !== null && (
        <div className="memory-scan" data-testid={`${ID}-proposals`}>
          <p className="memory-scan__title">{t("knowledge.scanTitle")}</p>
          {proposals.length === 0 ? (
            <p className="memory-entry__meta" data-testid={`${ID}-proposals-none`}>
              {t("knowledge.scanNone")}
            </p>
          ) : (
            <ul className="memory-list">
              {proposals.map((p) => (
                <ProposalRow
                  key={p.source}
                  proposal={p}
                  busy={busy}
                  onTake={() => {
                    onEdit(draftOfProposal(p), () => {
                      drop(p.source);
                    });
                  }}
                  onSkip={() => {
                    drop(p.source);
                  }}
                />
              ))}
            </ul>
          )}
          <div className="memory-entry__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={finishScan}
              data-testid={`${ID}-proposals-finish`}
            >
              {t("knowledge.scanFinish")}
            </Button>
          </div>
        </div>
      )}
      {flags.length > 0 && (
        <Card as="ul" className="memory-list memory-pointers" data-testid={`${ID}-pointers`}>
          {flags.map((flag) => (
            <PointerFlagRow
              key={flag.entry.id}
              flag={flag}
              busy={busy}
              onTake={() => {
                onEdit({
                  input: { title: "", summary: "", aliases: [], text: "", source: flag.target },
                  replaces: flag.entry.id,
                });
              }}
            />
          ))}
        </Card>
      )}
      {documents.length === 0 ? (
        <EmptyState data-testid={`${ID}-empty`}>{t("knowledge.empty")}</EmptyState>
      ) : (
        <Card as="ul" className="memory-list" data-testid={`${ID}-list`}>
          {documents.map((doc) => (
            <DocumentRow
              key={doc.id}
              doc={doc}
              busy={busy}
              confirming={confirming === doc.id}
              onEdit={() => {
                setConfirming(null);
                onEdit(draftOf(doc));
              }}
              onStatus={(active) => {
                act(
                  { action: "document_status", id: doc.id, active },
                  t(active ? "knowledge.restoredDone" : "knowledge.archivedDone", {
                    title: doc.title,
                  }),
                );
              }}
              onAskDelete={() => {
                setConfirming(doc.id);
              }}
              onCancelDelete={() => {
                setConfirming(null);
              }}
              onDelete={() => {
                setConfirming(null);
                act({ action: "delete_document", id: doc.id }, t("knowledge.deletedDone"));
              }}
            />
          ))}
        </Card>
      )}
    </section>
  );
}
