// The "Remember?" cards' rules (#2236): how an entry's line and a card's origin read. Pure logic.

import type { MemoryCard, MemoryEntry, MemoryKind } from "../../core/memoryApi";
import { t, tp, type MessageKey } from "../../i18n";

const KIND_TEXT: Readonly<Record<MemoryKind, MessageKey>> = {
  fact: "memory.kindFact",
  procedure: "memory.kindProcedure",
  preference: "memory.kindPreference",
  location: "memory.kindLocation",
};

/** "Procedure · All repositories · ≈ 12 tokens". */
export function entryMeta(entry: MemoryEntry): string {
  return [
    t(KIND_TEXT[entry.kind]),
    t("memory.scopeGlobal"),
    tp("memory.tokens", entry.tokens),
  ].join(" · ");
}

/** "Proposed by the worker on issue #12 in owner/name", or without an issue. */
export function cardOrigin(card: MemoryCard): string {
  return card.issue === null
    ? t("memoryInbox.originNone")
    : t("memoryInbox.origin", { number: card.issue.number, repo: card.issue.repo });
}

/** The entries of `cards` together: what the memory page calls "waiting" among the global ones. */
export function waitingEntries(cards: readonly MemoryCard[]): number {
  return cards.reduce((n, card) => n + card.entries.length, 0);
}
