// "Remember?" cards (#2236): what a worker proposed for the memory waits here, where the person
// decides anyway, instead of only in Settings → AI agents → Memory. One card per worker run, one
// decision per entry: Remember (active), Remove (archived, with Undo in a note), or Edit, then
// remember. With several entries waiting, they are ticked and decided together: Remember, Remove
// or Change scope. The cards are local (no forge issue) and count toward "needs you", but never
// notify. The core decides (`gitoodo_core::memory::inbox`); the rules of the lines are in
// memoryInboxModel.ts, those of the selection in ../memory/selection.ts.

import { useEffect, useState } from "react";
import { openUrl } from "../../core/api";
import { estimateTokens, memoryInbox, type MemoryCard } from "../../core/memoryApi";
import type {
  MemoryDecision,
  MemoryEntry,
  MemoryInboxRequest,
  MemoryScope,
} from "../../core/memoryApi";
import { t, tp } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { UndoToast, type UndoNote } from "../../ui/UndoToast";
import { BatchBar, SelectBox } from "../memory/BatchBar";
import { refusalText } from "../memory/memoryModel";
import {
  batchActions,
  NONE,
  prune,
  ticked,
  toggle,
  toggleAll,
  type BatchAction,
  type Selection,
} from "../memory/selection";
import { cardOrigin, entryMeta } from "./memoryInboxModel";
import { setMemoryCards, useMemoryCards, useMemoryRepos } from "./memoryInboxStore";

type Busy = Readonly<Record<number, boolean>>;

/** How long "Remembered." stays. */
const DONE_MS = 4000;

/** An entry's tick box, while several entries wait; `null` hides it. */
type Tick = { readonly checked: boolean; readonly onToggle: () => void } | null;

function Entry({
  entry,
  busy,
  tick,
  onDecide,
}: {
  readonly entry: MemoryEntry;
  readonly busy: boolean;
  readonly tick: Tick;
  readonly onDecide: (decision: MemoryDecision) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const testId = `memory-card-entry-${String(entry.id)}`;
  const textId = `${testId}-text`;
  return (
    <li className="memory-card__entry" data-testid={testId}>
      {draft === null ? (
        <div className="memory-card__line">
          {tick !== null && (
            <SelectBox
              id={entry.id}
              checked={tick.checked}
              disabled={busy}
              onToggle={tick.onToggle}
              testId={`${testId}-select`}
            />
          )}
          <p className="memory-card__text">{entry.text}</p>
        </div>
      ) : (
        <>
          <label className="memory-card__label" htmlFor={textId}>
            {t("memoryInbox.textLabel")}
          </label>
          <textarea
            id={textId}
            className="input memory-card__input"
            value={draft}
            rows={3}
            disabled={busy}
            autoFocus
            onChange={(event) => {
              setDraft(event.target.value);
            }}
            data-testid={`${testId}-input`}
          />
        </>
      )}
      <p className="memory-card__meta" data-testid={`${testId}-meta`}>
        {draft === null ? entryMeta(entry) : entryMeta({ ...entry, tokens: estimateTokens(draft) })}
      </p>
      <div className="memory-card__actions">
        {draft === null ? (
          <>
            <Button
              variant="primary"
              busy={busy}
              aria-label={t("memoryInbox.rememberOf", { text: entry.text })}
              onClick={() => {
                onDecide({ decision: "remember" });
              }}
              data-testid={`${testId}-remember`}
            >
              {t("memoryInbox.remember")}
            </Button>
            <Button
              variant="secondary"
              disabled={busy}
              aria-label={t("memoryInbox.editOf", { text: entry.text })}
              onClick={() => {
                setDraft(entry.text);
              }}
              data-testid={`${testId}-edit`}
            >
              {t("memoryInbox.edit")}
            </Button>
            <Button
              variant="secondary"
              disabled={busy}
              aria-label={t("memoryInbox.removeOf", { text: entry.text })}
              onClick={() => {
                onDecide({ decision: "remove" });
              }}
              data-testid={`${testId}-remove`}
            >
              {t("memoryInbox.remove")}
            </Button>
          </>
        ) : (
          <>
            <Button
              variant="primary"
              busy={busy}
              disabled={draft.trim() === ""}
              onClick={() => {
                onDecide({ decision: "remember", text: draft });
              }}
              data-testid={`${testId}-save`}
            >
              {t("memoryInbox.save")}
            </Button>
            <Button
              variant="secondary"
              disabled={busy}
              onClick={() => {
                setDraft(null);
              }}
              data-testid={`${testId}-cancel`}
            >
              {t("memoryInbox.cancel")}
            </Button>
          </>
        )}
      </div>
    </li>
  );
}

function Card({
  card,
  busy,
  tick,
  onDecide,
}: {
  readonly card: MemoryCard;
  readonly busy: Busy;
  readonly tick: (entry: MemoryEntry) => Tick;
  readonly onDecide: (entry: MemoryEntry, decision: MemoryDecision) => void;
}) {
  const url = card.issue?.url ?? null;
  return (
    <li className="memory-card" data-testid="memory-card" data-key={card.key}>
      <h3 className="memory-card__title">{t("memoryInbox.title")}</h3>
      <p className="memory-card__origin" data-testid="memory-card-origin">
        {cardOrigin(card)}
        {url !== null && card.issue !== null && (
          <>
            {" · "}
            <button
              type="button"
              className="intake-link"
              onClick={() => {
                void openUrl(url).catch(() => undefined);
              }}
              data-testid="memory-card-issue"
            >
              {t("memoryInbox.openIssue", { number: card.issue.number })}
            </button>
          </>
        )}
      </p>
      <ul className="memory-card__entries">
        {card.entries.map((entry) => (
          <Entry
            key={entry.id}
            entry={entry}
            busy={busy[entry.id] === true}
            tick={tick(entry)}
            onDecide={(decision) => {
              onDecide(entry, decision);
            }}
          />
        ))}
      </ul>
    </li>
  );
}

/** The cards; nothing while no proposal waits. */
export function MemoryCards() {
  // The same list the "needs you" number counts (#919).
  const cards = useMemoryCards();
  const repos = useMemoryRepos();
  const { openSettingsAt } = useRouter();
  const [busy, setBusy] = useState<Busy>({});
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selection, setSelection] = useState<Selection>(NONE);
  const [note, setNote] = useState<UndoNote | null>(null);
  // A confirmation is a moment: it goes after a few seconds, and with the last card the section.
  useEffect(() => {
    if (done === null) return undefined;
    const timer = window.setTimeout(() => {
      setDone(null);
    }, DONE_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [done]);

  const ids = cards.flatMap((card) => card.entries.map((e) => e.id));
  const selected = prune(selection, ids);
  // Ticking pays off with several entries; one waits for its own buttons.
  const bundled = ids.length > 1;

  /** Sends `request` for `entries`; `then` runs once it is done. */
  const send = (request: MemoryInboxRequest, entries: readonly number[], then: () => void) => {
    const mark = (on: boolean) => {
      setBusy((b) => ({ ...b, ...Object.fromEntries(entries.map((id) => [id, on])) }));
    };
    mark(true);
    setError(null);
    memoryInbox(request).then(
      (reply) => {
        mark(false);
        setMemoryCards(reply);
        if (reply.refused === null) then();
        else {
          setDone(null);
          setError(refusalText(reply.refused));
        }
      },
      () => {
        mark(false);
        setError(refusalText({ code: "failed", detail: "" }));
      },
    );
  };

  /** Removed: a note with Undo, which puts the entries back on their cards. */
  const removed = (entries: readonly number[]) => {
    setDone(null);
    setSelection(NONE);
    setNote((last) => ({
      key: (last?.key ?? 0) + 1,
      text: t("memory.removedCount", { entries: tp("memory.entries", entries.length) }),
      undo: () => {
        send({ action: "batch", ids: entries, change: "restore" }, entries, () => {
          setDone(t("memory.undoneCount", { entries: tp("memory.entries", entries.length) }));
        });
      },
    }));
  };

  const decide = (entry: MemoryEntry, decision: MemoryDecision) => {
    send({ action: "decide", id: entry.id, ...decision }, [entry.id], () => {
      if (decision.decision === "remove") removed([entry.id]);
      else setDone(t("memoryInbox.remembered"));
    });
  };

  const batch = (action: BatchAction, scope?: MemoryScope) => {
    const chosen = ticked(selected, ids);
    const entries = tp("memory.entries", chosen.length);
    switch (action) {
      case "remember":
        send({ action: "batch", ids: chosen, change: "remember" }, chosen, () => {
          setSelection(NONE);
          setDone(t("memory.rememberedCount", { entries }));
        });
        return;
      case "remove":
        send({ action: "batch", ids: chosen, change: "remove" }, chosen, () => {
          removed(chosen);
        });
        return;
      case "scope":
        send(
          {
            action: "batch",
            ids: chosen,
            change: "scope",
            scope: scope ?? { type: "global" },
          },
          chosen,
          () => {
            setSelection(NONE);
            setDone(t("memory.scopeChangedCount", { entries }));
          },
        );
        return;
      case "delete":
        // The cards hold proposals, never archived entries: nothing to delete for good here.
        return;
    }
  };

  const toast = (
    <UndoToast
      note={note}
      undoLabel={t("memory.undo")}
      onClose={() => {
        setNote(null);
      }}
      testId="memory-cards-toast"
    />
  );
  if (cards.length === 0 && done === null && error === null) return toast;
  const anyBusy = Object.values(busy).some(Boolean);

  return (
    <>
      <section
        className="intake-bundle memory-cards"
        aria-label={t("memoryInbox.title")}
        data-testid="memory-cards"
      >
        {cards.length > 0 && (
          <p className="intake-bundle__hint" data-testid="memory-cards-count">
            {tp("memory.waitingEntries", ids.length)} {t("memoryInbox.local")}
          </p>
        )}
        {error !== null && <ErrorBar message={error} testId="memory-cards-error" />}
        <p className="memory-cards__done" role="status" data-testid="memory-cards-done">
          {done ?? ""}
        </p>
        {bundled && (
          <BatchBar
            shown={ids}
            selected={ticked(selected, ids)}
            actions={batchActions(false)}
            repos={repos}
            busy={anyBusy}
            onToggleAll={() => {
              setSelection(toggleAll(selected, ids));
            }}
            onClear={() => {
              setSelection(NONE);
            }}
            onAct={batch}
            testId="memory-cards-batch"
          />
        )}
        {cards.length > 0 && (
          <ul className="intake-bundle__rows">
            {cards.map((card) => (
              <Card
                key={card.key}
                card={card}
                busy={busy}
                tick={(entry) =>
                  bundled
                    ? {
                        checked: selected.has(entry.id),
                        onToggle: () => {
                          setSelection(toggle(selected, entry.id));
                        },
                      }
                    : null
                }
                onDecide={decide}
              />
            ))}
          </ul>
        )}
        <div className="memory-card__actions">
          <Button
            variant="secondary"
            onClick={() => {
              openSettingsAt("entry:memory");
            }}
            data-testid="memory-cards-all"
          >
            {t("memoryInbox.openMemory")}
          </Button>
        </div>
      </section>
      {/* Outside the bundle's frame, so the room it leaves for the note stays below the cards. */}
      {toast}
    </>
  );
}
