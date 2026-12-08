// The phone's "Remember?" cards (#2236): offered only by a desktop that lists them, read as the
// desktop's, and counted with the questions on the badge.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { PhoneMemoryCard } from "./client";
import { MemoryCards } from "./MemoryCards";
import { memoryCards, memoryMeta, memoryOrigin } from "./memoryModel";
import { capabilitiesOf, implied, VERSION } from "./protocol";
import { m } from "./texts";

const card: PhoneMemoryCard = {
  key: "run:r1",
  issue: { account: "nas", repo: "o/r", number: 412, url: "https://forge.example/o/r/issues/412" },
  entries: [
    { id: 3, text: "Signing fails offline: build unsigned.", kind: "procedure", tokens: 9 },
    { id: 4, text: "UI checks need the lab Mac.", kind: "fact", tokens: 7 },
  ],
  tokens: 16,
};

it("shows the cards only from a desktop that lists them, never by version", () => {
  expect(capabilitiesOf({ caps: ["memory", "teleport"] }, VERSION)).toEqual(["memory"]);
  expect(implied(VERSION)).not.toContain("memory");
  expect(memoryCards([card], true)).toEqual([card]);
  expect(memoryCards([card], false)).toEqual([]);
  // None waits: the desktop leaves the field out.
  expect(memoryCards(undefined, true)).toEqual([]);
});

it("names kind, scope and tokens per entry and the issue per card", () => {
  const [first] = card.entries;
  if (first === undefined) throw new Error("no entry");
  expect(memoryMeta(first)).toBe(
    [m("memoryKindProcedure"), m("memoryScopeGlobal"), m("memoryTokens", { count: 9 })].join(" · "),
  );
  expect(memoryOrigin(card)).toBe(m("memoryOrigin", { number: 412, repo: "o/r" }));
  expect(memoryOrigin({ ...card, issue: null })).toBe(m("memoryOriginNone"));
});

const cardsHtml = (cards: readonly PhoneMemoryCard[]) =>
  renderToStaticMarkup(
    createElement(MemoryCards, { cards, busy: null, onDecide: () => undefined }),
  );

it("offers Remember, Edit and Remove per entry, and ticks with several waiting", () => {
  const html = cardsHtml([card]);
  for (const action of ["remember", "edit", "remove", "select"]) {
    expect(html).toContain(`data-testid="mobile-memory-entry-3-${action}"`);
  }
  expect(html).not.toContain("-discard");
  expect(html).toContain('data-testid="mobile-memory-all"');
  // Nothing ticked yet: no batch buttons.
  expect(html).not.toContain('data-testid="mobile-memory-batch-remember"');
});

it("shows no tick boxes while one entry waits", () => {
  const [first] = card.entries;
  if (first === undefined) throw new Error("no entry");
  const html = cardsHtml([{ ...card, entries: [first], tokens: first.tokens }]);
  expect(html).not.toContain('type="checkbox"');
  expect(html).toContain('data-testid="mobile-memory-entry-3-remove"');
});
