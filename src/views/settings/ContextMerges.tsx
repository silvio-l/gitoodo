// Duplicate context files a repository keeps only on this computer (#2547): the file changed last
// is proposed as the source, the others become a reference to it (a symlink, on Windows a short
// reference file). A person sees the source, may pick another one, compares the contents on request
// and merges (every file is backed up first) or keeps them apart.

import { useState } from "react";
import type { ContextMerge } from "../../core/api";
import { formatDateTime, formatEarlier, formatList, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Side } from "./ContextProposals";

/** The files of `merge` that become a reference when `source` is the source. */
export function mergeReferences(merge: ContextMerge, source: string): readonly string[] {
  return merge.files.map((file) => file.name).filter((name) => name !== source);
}

function MergeItem({
  merge,
  busy,
  id,
  onAccept,
  onDiscard,
}: {
  readonly merge: ContextMerge;
  readonly busy: string | null;
  readonly id: string;
  readonly onAccept: (merge: ContextMerge, source: string) => void;
  readonly onDiscard: (merge: ContextMerge) => void;
}) {
  const [source, setSource] = useState(merge.source);
  const [open, setOpen] = useState(false);
  // When the item was shown: a change today shows only its time, an older one its day too.
  const [now] = useState(() => Date.now());
  const references = mergeReferences(merge, source);
  return (
    <li className="context-proposal" data-testid={id}>
      <p className="context-proposal__head" title={merge.folder}>
        {t("repoContext.mergeLead", {
          files: formatList(merge.files.map((file) => file.name)),
          similarity: merge.similarity,
        })}
      </p>
      <fieldset className="context-merge__source">
        <legend className="context-proposal__side-label">{t("repoContext.mergeSource")}</legend>
        {merge.files.map((file) => {
          const changed = file.modified === null ? NaN : Date.parse(file.modified);
          return (
            <label key={file.name} className="context-merge__choice">
              <input
                type="radio"
                name={`${id}-source`}
                value={file.name}
                checked={source === file.name}
                disabled={busy !== null}
                onChange={() => {
                  setSource(file.name);
                }}
                data-testid={`${id}-source-${file.name}`}
              />
              <span className="context-merge__name">{file.name}</span>
              <span
                className="context-merge__facts"
                title={Number.isNaN(changed) ? undefined : formatDateTime(changed)}
              >
                {Number.isNaN(changed)
                  ? t("repoContext.mergeTokens", { tokens: file.tokens })
                  : t("repoContext.mergeFacts", {
                      tokens: file.tokens,
                      changed: formatEarlier(changed, now),
                    })}
              </span>
            </label>
          );
        })}
      </fieldset>
      <p className="context-proposal__reason" data-testid={`${id}-plan`}>
        {t("repoContext.mergePlan", { source, references: formatList(references) })}
      </p>
      <button
        type="button"
        className="repo-context__link context-proposal__toggle"
        aria-expanded={open}
        aria-controls={`${id}-diff`}
        onClick={() => {
          setOpen((now) => !now);
        }}
        data-testid={`${id}-show`}
      >
        {t("repoContext.mergeShow")}
      </button>
      {open && (
        <div
          id={`${id}-diff`}
          className="context-proposal__diff context-proposal__pair"
          data-testid={`${id}-diff`}
        >
          {merge.files.map((file) => (
            <Side
              key={file.name}
              label={file.name}
              text={file.content}
              empty={t("repoContext.proposalRemoved")}
            />
          ))}
        </div>
      )}
      <div className="context-proposal__actions">
        <Button
          variant="primary"
          busy={busy !== null}
          aria-busy={busy === merge.id}
          onClick={() => {
            onAccept(merge, source);
          }}
          data-testid={`${id}-accept`}
        >
          {t("repoContext.mergeAccept")}
        </Button>
        <Button
          variant="secondary"
          busy={busy !== null}
          onClick={() => {
            onDiscard(merge);
          }}
          data-testid={`${id}-discard`}
        >
          {t("repoContext.mergeDiscard")}
        </Button>
      </div>
    </li>
  );
}

export function ContextMerges({
  merges,
  busy,
  testId,
  onAccept,
  onDiscard,
}: {
  readonly merges: readonly ContextMerge[];
  /** The proposal being merged or discarded. */
  readonly busy: string | null;
  readonly testId: string;
  readonly onAccept: (merge: ContextMerge, source: string) => void;
  readonly onDiscard: (merge: ContextMerge) => void;
}) {
  if (merges.length === 0) return null;
  return (
    <section className="context-proposals" data-testid={testId} aria-busy={busy !== null}>
      <p className="context-proposals__title">{t("repoContext.mergeTitle")}</p>
      <ul className="context-proposals__list">
        {merges.map((merge) => (
          <MergeItem
            key={merge.id}
            merge={merge}
            busy={busy}
            id={`${testId}-${merge.id}`}
            onAccept={onAccept}
            onDiscard={onDiscard}
          />
        ))}
      </ul>
    </section>
  );
}
