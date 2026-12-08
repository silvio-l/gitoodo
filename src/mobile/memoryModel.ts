// The phone's "Remember?" cards (#2236): how an entry's line and a card's origin read, the same
// as the desktop's (src/views/questions/memoryInboxModel.ts). Pure logic.

import type { PhoneMemoryCard, PhoneMemoryEntry } from "./client";
import { m, type TextKey } from "./texts";

const KIND_TEXT: Readonly<Record<PhoneMemoryEntry["kind"], TextKey>> = {
  fact: "memoryKindFact",
  procedure: "memoryKindProcedure",
  preference: "memoryKindPreference",
  location: "memoryKindLocation",
};

/** "Procedure · All repositories · ≈ 12 tokens": every card holds global entries only. */
export function memoryMeta(entry: PhoneMemoryEntry): string {
  return [
    m(KIND_TEXT[entry.kind]),
    m("memoryScopeGlobal"),
    m("memoryTokens", { count: entry.tokens }),
  ].join(" · ");
}

/** "Proposed by the worker on issue #12 in owner/name", or without an issue. */
export function memoryOrigin(card: PhoneMemoryCard): string {
  return card.issue === null
    ? m("memoryOriginNone")
    : m("memoryOrigin", { number: card.issue.number, repo: card.issue.repo });
}

/** The cards of a sync reply; none from a desktop that does not offer them. */
export function memoryCards(
  cards: readonly PhoneMemoryCard[] | undefined,
  offered: boolean,
): readonly PhoneMemoryCard[] {
  return offered ? (cards ?? []) : [];
}
