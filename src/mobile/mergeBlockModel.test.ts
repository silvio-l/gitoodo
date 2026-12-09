// The phone's cards of merges held back (#3032): offered only by a desktop that lists them, the
// same buttons as the desktop's card, in the phone's language.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { MergeBlockEntry } from "../core/api";
import { MergeBlockCards } from "./MergeBlockCards";
import { cardActions, cardLinks, mergeBlockCards } from "./mergeBlockModel";
import { capabilitiesOf, implied, VERSION } from "./protocol";
import { mergeText } from "./texts";

function entry(
  cause: MergeBlockEntry["block"]["cause"],
  extra: Partial<MergeBlockEntry["block"]> = {},
  fixed = false,
): MergeBlockEntry {
  return {
    account: "nas",
    repo: "o/r",
    pull: 7,
    issue: 3,
    since: 1,
    fixed,
    block: {
      cause,
      forge: "gitea",
      branch: "dev",
      login: "bot",
      fixable: false,
      settings_url: "https://forge.example/o/r/settings/branches",
      pull_url: "https://forge.example/o/r/pulls/7",
      ...extra,
    },
  };
}

const promise = entry("promise", {
  head: "abc1234",
  promises: [{ promise: "No secrets in logs", unmet: "failed" }],
});

const html = (cards: readonly MergeBlockEntry[], busy: string | null = null) =>
  renderToStaticMarkup(createElement(MergeBlockCards, { cards, busy, onAct: () => undefined }));

it("shows the cards only from a desktop that lists them, never by version", () => {
  expect(capabilitiesOf({ caps: ["merge_blocks", "teleport"] }, VERSION)).toEqual(["merge_blocks"]);
  expect(implied(VERSION)).not.toContain("merge_blocks");
  expect(mergeBlockCards([promise], true)).toEqual([promise]);
  expect(mergeBlockCards([promise], false)).toEqual([]);
  expect(mergeBlockCards(undefined, true)).toEqual([]);
});

it("leaves out what the orchestrator fixes itself and what only waits to be confirmed", () => {
  const cards = [entry("outdated"), entry("check_failing"), entry("approvals", {}, true), promise];
  expect(mergeBlockCards(cards, true)).toEqual([promise]);
});

it("offers Run the check and Merge anyway for promises, Try again where nothing is at fault", () => {
  expect(cardActions(promise).map((a) => a.action)).toEqual(["rerun", "waive"]);
  expect(cardActions(promise).map((a) => a.label)).toEqual([
    mergeText("promiseRerun"),
    mergeText("promiseWaive"),
  ]);
  // A card written before it knew its head offers neither.
  expect(cardActions(entry("promise"))).toEqual([]);
  expect(cardActions(entry("server")).map((a) => a.action)).toEqual(["retry"]);
  expect(cardActions(entry("check_not_run"))[0]?.label).toBe(mergeText("rerun"));
  // A setting is changed on the forge, not by a button.
  expect(cardActions(entry("approvals"))).toEqual([]);
});

it("links the pull request, and the setting only where a setting is at fault", () => {
  expect(cardLinks(promise).setting).toBeNull();
  expect(cardLinks(promise).pull).toBe("https://forge.example/o/r/pulls/7");
  expect(cardLinks(entry("approvals")).setting).toBe("https://forge.example/o/r/settings/branches");
});

it("renders the card with its promises and buttons, and nothing when none waits", () => {
  const out = html([promise]);
  expect(out).toContain('data-testid="mobile-merge-block-7-rerun"');
  expect(out).toContain('data-testid="mobile-merge-block-7-waive"');
  expect(out).toContain("No secrets in logs");
  expect(out).not.toContain("disabled");
  expect(html([promise], "nas|o/r|7")).toContain("disabled");
  expect(html([])).toBe("");
});
