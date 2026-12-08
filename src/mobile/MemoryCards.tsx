// "Remember?" on the phone (#2236): the cards the desktop shows under "Asked of me", with the same
// three decisions per entry (Remove offers Undo in the notice). With several entries waiting they
// are ticked and remembered or removed together; Change scope stays on the desktop, which knows
// the repositories. They count toward the badge with the questions, never notify, and stay
// private: no issue is made.

import { useState } from "react";
import type { MemoryDecision, PhoneMemoryCard, PhoneMemoryEntry } from "./client";
import { memoryMeta, memoryOrigin } from "./memoryModel";
import { m } from "./texts";

function Entry({
  entry,
  busy,
  tick,
  onDecide,
}: {
  readonly entry: PhoneMemoryEntry;
  readonly busy: boolean;
  /** The tick box while several entries wait; `null` hides it. */
  readonly tick: { readonly checked: boolean; readonly onToggle: () => void } | null;
  readonly onDecide: (decision: MemoryDecision, text: string | null) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const testId = `mobile-memory-entry-${String(entry.id)}`;
  const fieldId = `${testId}-text`;
  return (
    <li className="m-memory-entry" data-testid={testId}>
      {draft === null ? (
        <label className="m-memory-line">
          {tick === null ? null : (
            <input
              type="checkbox"
              className="m-memory-tick"
              checked={tick.checked}
              disabled={busy}
              aria-label={m("memorySelect", { text: entry.text })}
              onChange={tick.onToggle}
              data-testid={`${testId}-select`}
            />
          )}
          <span className="m-memory-text">{entry.text}</span>
        </label>
      ) : (
        <>
          <label className="m-small" htmlFor={fieldId}>
            {m("memoryTextLabel")}
          </label>
          <textarea
            id={fieldId}
            className="m-input"
            rows={3}
            value={draft}
            disabled={busy}
            onChange={(event) => {
              setDraft(event.target.value);
            }}
            data-testid={`${testId}-input`}
          />
        </>
      )}
      <p className="m-row-meta">{memoryMeta(entry)}</p>
      <div className="m-actions">
        {draft === null ? (
          <>
            <button
              type="button"
              className="m-button"
              disabled={busy}
              aria-label={m("memoryRememberOf", { text: entry.text })}
              onClick={() => {
                onDecide("remember", null);
              }}
              data-testid={`${testId}-remember`}
            >
              {m("memoryRemember")}
            </button>
            <button
              type="button"
              className="m-button m-quiet"
              disabled={busy}
              aria-label={m("memoryEditOf", { text: entry.text })}
              onClick={() => {
                setDraft(entry.text);
              }}
              data-testid={`${testId}-edit`}
            >
              {m("memoryEdit")}
            </button>
            <button
              type="button"
              className="m-button m-quiet"
              disabled={busy}
              aria-label={m("memoryRemoveOf", { text: entry.text })}
              onClick={() => {
                onDecide("remove", null);
              }}
              data-testid={`${testId}-remove`}
            >
              {m("memoryRemove")}
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className="m-button"
              disabled={busy || draft.trim() === ""}
              onClick={() => {
                onDecide("remember", draft);
              }}
              data-testid={`${testId}-save`}
            >
              {m("memorySave")}
            </button>
            <button
              type="button"
              className="m-button m-quiet"
              disabled={busy}
              onClick={() => {
                setDraft(null);
              }}
              data-testid={`${testId}-cancel`}
            >
              {m("memoryCancel")}
            </button>
          </>
        )}
      </div>
    </li>
  );
}

/** The waiting cards, under the questions; nothing while none waits. */
export function MemoryCards({
  cards,
  busy,
  onDecide,
}: {
  readonly cards: readonly PhoneMemoryCard[];
  /** The entry whose decision is on its way, if any. */
  readonly busy: number | null;
  /** One entry's decision, or the ticked entries' (`text` only for one). */
  readonly onDecide: (
    entries: readonly PhoneMemoryEntry[],
    decision: MemoryDecision,
    text: string | null,
  ) => void;
}) {
  const [ticked, setTicked] = useState<ReadonlySet<number>>(() => new Set());
  if (cards.length === 0) return null;
  const all = cards.flatMap((card) => card.entries);
  const chosen = all.filter((entry) => ticked.has(entry.id));
  const bundled = all.length > 1;
  const working = busy !== null;
  const decideChosen = (decision: MemoryDecision) => {
    setTicked(new Set());
    onDecide(chosen, decision, null);
  };
  return (
    <section className="m-memory" data-testid="mobile-memory" aria-labelledby="m-memory-head">
      <h2 id="m-memory-head" className="m-memory-head">
        {m("memorySection", { count: all.length })}
      </h2>
      <p className="m-muted m-small">{m("memoryNote")}</p>
      {bundled ? (
        <div className="m-memory-batch" data-testid="mobile-memory-batch">
          <label className="m-memory-line">
            <input
              type="checkbox"
              className="m-memory-tick"
              checked={chosen.length === all.length}
              ref={(box) => {
                if (box !== null)
                  box.indeterminate = chosen.length > 0 && chosen.length < all.length;
              }}
              disabled={working}
              onChange={() => {
                setTicked(chosen.length === all.length ? new Set() : new Set(all.map((e) => e.id)));
              }}
              data-testid="mobile-memory-all"
            />
            <span>{m("memorySelectAll")}</span>
          </label>
          {chosen.length === 0 ? null : (
            <div className="m-actions">
              <button
                type="button"
                className="m-button"
                disabled={working}
                onClick={() => {
                  decideChosen("remember");
                }}
                data-testid="mobile-memory-batch-remember"
              >
                {m("memoryRememberSelected", { count: chosen.length })}
              </button>
              <button
                type="button"
                className="m-button m-quiet"
                disabled={working}
                onClick={() => {
                  decideChosen("remove");
                }}
                data-testid="mobile-memory-batch-remove"
              >
                {m("memoryRemoveSelected", { count: chosen.length })}
              </button>
            </div>
          )}
        </div>
      ) : null}
      <ul className="m-list">
        {cards.map((card) => (
          <li key={card.key} className="m-card m-memory-card" data-testid="mobile-memory-card">
            <p className="m-row-repo">
              {memoryOrigin(card)}
              {card.issue?.url == null ? null : (
                <>
                  {" · "}
                  <a
                    className="m-inline-link"
                    href={card.issue.url}
                    target="_blank"
                    rel="noreferrer noopener"
                    data-testid="mobile-memory-issue"
                  >
                    {m("memoryOpenIssue", { number: card.issue.number })}
                  </a>
                </>
              )}
            </p>
            <ul className="m-memory-entries">
              {card.entries.map((entry) => (
                <Entry
                  key={entry.id}
                  entry={entry}
                  busy={working}
                  tick={
                    bundled
                      ? {
                          checked: ticked.has(entry.id),
                          onToggle: () => {
                            setTicked((t) => {
                              const next = new Set(t);
                              if (!next.delete(entry.id)) next.add(entry.id);
                              return next;
                            });
                          },
                        }
                      : null
                  }
                  onDecide={(decision, text) => {
                    onDecide([entry], decision, text);
                  }}
                />
              ))}
            </ul>
          </li>
        ))}
      </ul>
    </section>
  );
}
