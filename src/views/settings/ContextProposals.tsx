// The proposed changes of a repository's local context files (#2546): files the repository keeps
// only in the working copy on this computer never go into a pull request (#2545); each change waits
// here with its before/after view for a person to accept (the old version is backed up first) or
// discard it.

import { useState } from "react";
import type { ContextChange, ContextProposal } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";

/** One side of a before/after pair: the text, or a word for a side that has none. */
export function Side({
  label,
  text,
  empty,
}: {
  readonly label: string;
  readonly text: string | null;
  readonly empty: string;
}) {
  const none = text === null || text.trim() === "";
  return (
    <div className="context-proposal__side">
      <span className="context-proposal__side-label">{label}</span>
      {none ? (
        <span className="context-proposal__none">{empty}</span>
      ) : (
        <pre className="context-proposal__text">{text}</pre>
      )}
    </div>
  );
}

function Pair({
  before,
  after,
}: {
  readonly before: string | null;
  readonly after: string | null;
}) {
  return (
    <div className="context-proposal__pair">
      <Side
        label={t("repoContext.proposalBefore")}
        text={before}
        empty={t("repoContext.proposalNew")}
      />
      <Side
        label={t("repoContext.proposalAfter")}
        text={after}
        empty={t("repoContext.proposalRemoved")}
      />
    </div>
  );
}

/** The before/after view: each checked change with its reason, or the whole file without any. */
export function ProposalChanges({ proposal }: { readonly proposal: ContextProposal }) {
  const changes: readonly ContextChange[] = proposal.changes;
  if (changes.length === 0) return <Pair before={proposal.before} after={proposal.after} />;
  return (
    <ol className="context-proposal__changes">
      {changes.map((change) => (
        <li key={change.index} className="context-proposal__change">
          {change.reason !== "" && <p className="context-proposal__reason">{change.reason}</p>}
          <Pair before={change.before} after={change.after} />
        </li>
      ))}
    </ol>
  );
}

function ProposalItem({
  proposal,
  busy,
  id,
  onAccept,
  onDiscard,
}: {
  readonly proposal: ContextProposal;
  readonly busy: string | null;
  readonly id: string;
  readonly onAccept: (proposal: ContextProposal) => void;
  readonly onDiscard: (proposal: ContextProposal) => void;
}) {
  // A button, not a native disclosure: it is pressable for keyboard, screen readers and automation.
  const [open, setOpen] = useState(false);
  return (
    <li className="context-proposal" data-testid={id}>
      <p className="context-proposal__head" title={proposal.path}>
        {t("repoContext.proposalTokens", {
          file: proposal.file,
          before: proposal.tokens_before,
          after: proposal.tokens_after,
        })}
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
        {t("repoContext.proposalShow")}
      </button>
      {open && (
        <div id={`${id}-diff`} className="context-proposal__diff" data-testid={`${id}-diff`}>
          <ProposalChanges proposal={proposal} />
        </div>
      )}
      <div className="context-proposal__actions">
        <Button
          variant="primary"
          busy={busy !== null}
          aria-busy={busy === proposal.id}
          onClick={() => {
            onAccept(proposal);
          }}
          data-testid={`${id}-accept`}
        >
          {t("repoContext.proposalAccept")}
        </Button>
        <Button
          variant="secondary"
          busy={busy !== null}
          onClick={() => {
            onDiscard(proposal);
          }}
          data-testid={`${id}-discard`}
        >
          {t("repoContext.proposalDiscard")}
        </Button>
      </div>
    </li>
  );
}

export function ContextProposals({
  proposals,
  busy,
  testId,
  onAccept,
  onDiscard,
}: {
  readonly proposals: readonly ContextProposal[];
  /** The proposal being accepted or discarded. */
  readonly busy: string | null;
  readonly testId: string;
  readonly onAccept: (proposal: ContextProposal) => void;
  readonly onDiscard: (proposal: ContextProposal) => void;
}) {
  if (proposals.length === 0) return null;
  return (
    <section className="context-proposals" data-testid={testId} aria-busy={busy !== null}>
      <p className="context-proposals__title">{t("repoContext.proposalsTitle")}</p>
      <ul className="context-proposals__list">
        {proposals.map((proposal) => (
          <ProposalItem
            key={proposal.id}
            proposal={proposal}
            busy={busy}
            id={`${testId}-${proposal.id}`}
            onAccept={onAccept}
            onDiscard={onDiscard}
          />
        ))}
      </ul>
    </section>
  );
}
