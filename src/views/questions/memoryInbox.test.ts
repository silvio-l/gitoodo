// "Remember?" cards (#2236): the lines of a card, and the browser demo's cards and decisions,
// which follow `gitoodo_core::memory::inbox`.

import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { MemoryCard, MemoryInboxReply, MemoryInboxRequest } from "../../core/memoryApi";
import { setLanguage } from "../../i18n";
import { memoryHandlers, resetDemoMemory } from "../../platform/demo/memory";
import { cardOrigin, entryMeta, waitingEntries } from "./memoryInboxModel";

function firstCard(): MemoryCard {
  const card = inbox({ action: "list" }).cards[0];
  if (card === undefined) throw new Error("no card");
  return card;
}

function inbox(request: MemoryInboxRequest): MemoryInboxReply {
  const handler = memoryHandlers["memory_inbox"];
  if (handler === undefined) throw new Error("no demo handler");
  return handler({ request }) as MemoryInboxReply;
}

beforeEach(() => {
  resetDemoMemory();
  setLanguage("en");
});

afterEach(() => {
  setLanguage("de");
});

describe("Remember? cards", () => {
  it("bundle the global proposals of one run in one card; repository ones get none", () => {
    const { cards } = inbox({ action: "list" });
    expect(cards).toHaveLength(1);
    const card = firstCard();
    expect(card.entries).toHaveLength(2);
    expect(card.entries.every((e) => e.scope.type === "global")).toBe(true);
    expect(card.tokens).toBe(card.entries.reduce((n, e) => n + e.tokens, 0));
    expect(waitingEntries(cards)).toBe(2);
  });

  it("name the origin with the issue, and kind, scope and tokens per entry", () => {
    const card = firstCard();
    expect(cardOrigin(card)).toBe("Proposed by the worker on issue #412 in acme/web-app");
    expect(cardOrigin({ ...card, issue: null })).toBe("Proposed by a worker");
    const entry = card.entries[0];
    if (entry === undefined) throw new Error("no entry");
    expect(entryMeta(entry)).toBe(
      `Procedure · All repositories · ≈ ${String(entry.tokens)} tokens`,
    );
  });

  it("remember, edit and remove decide one entry each and leave the card when none waits", () => {
    const [first, second] = firstCard().entries;
    if (first === undefined || second === undefined) throw new Error("no entries");
    const after = inbox({ action: "decide", id: first.id, decision: "remove" });
    expect(after.refused).toBeNull();
    expect(after.cards[0]?.entries.map((e) => e.id)).toEqual([second.id]);
    const edited = inbox({
      action: "decide",
      id: second.id,
      decision: "remember",
      text: "UI checks run on the lab Mac.",
    });
    expect(edited).toMatchObject({ cards: [], refused: null });
    // Decided already: refused, and the list shows the state now.
    expect(inbox({ action: "decide", id: first.id, decision: "remember" }).refused).toEqual({
      code: "decided",
      id: first.id,
    });
  });

  it("refuse an empty edit and keep the card", () => {
    const entry = firstCard().entries[0];
    if (entry === undefined) throw new Error("no entry");
    const reply = inbox({ action: "decide", id: entry.id, decision: "remember", text: " " });
    expect(reply.refused).toEqual({ code: "empty" });
    expect(reply.cards).toHaveLength(1);
  });

  it("remove with undo puts the entry back on its card", () => {
    const [first] = firstCard().entries;
    if (first === undefined) throw new Error("no entry");
    expect(
      inbox({ action: "decide", id: first.id, decision: "remove" }).cards[0]?.entries,
    ).toHaveLength(1);
    const back = inbox({ action: "batch", ids: [first.id], change: "restore" });
    expect(back.refused).toBeNull();
    expect(back.cards[0]?.entries.map((e) => e.id)).toContain(first.id);
  });

  it("decide the ticked entries together, all or none", () => {
    const ids = firstCard().entries.map((e) => e.id);
    const [first] = ids;
    if (first === undefined) throw new Error("no entry");
    inbox({ action: "decide", id: first, decision: "remember" });
    // One of them is decided already: nothing changes.
    const refused = inbox({ action: "batch", ids, change: "remove" });
    expect(refused.refused).toEqual({ code: "decided", id: first });
    expect(refused.cards[0]?.entries).toHaveLength(1);
    const rest = ids.filter((id) => id !== first);
    const scoped = inbox({
      action: "batch",
      ids: rest,
      change: "scope",
      scope: refused.repos[0] ?? { type: "global" },
    });
    expect(scoped.refused).toBeNull();
    // Moved to one repository: it waits on the memory page, not as a card.
    expect(scoped.cards).toEqual([]);
  });
});
