import { describe, expect, it } from "vitest";
import { INITIAL, reduce, type LineRef, type RouterState } from "../../state/router";
import type { IssueState } from "./repoActivity";
import {
  lineShown,
  lineTarget,
  openLine,
  type LineNavigation,
  type LineTarget,
} from "./lineTarget";

const PLACE = { key: "fj/me/app", account: "fj", repo: "me/app" };
const LINE: LineRef = { row: "r:fj/me/app", repo: "fj/me/app", number: 7 };

/** A navigation that drives the real router reducer, like the router's own calls do. */
function nav(start: RouterState = INITIAL): { nav: LineNavigation; state: () => RouterState } {
  let state = start;
  return {
    nav: {
      openRepoAt: (key, focus, line) => {
        state = reduce(
          state,
          line === undefined ? { type: "repo", key, focus } : { type: "repo", key, focus, line },
        );
      },
      openDetail: (item) => {
        state = reduce(state, { type: "detail", item });
      },
      showTab: (tab) => {
        state = reduce(state, { type: "tab", tab });
      },
      markLine: (line) => {
        state = reduce(state, { type: "line", line });
      },
    },
    state: () => state,
  };
}

describe("lineTarget: where a line under a repository leads", () => {
  it.each<[IssueState, LineTarget]>([
    // A running worker: its session large on the repo page, as Enter on its tile.
    ["working", { kind: "repo", key: "fj/me/app", focus: { kind: "session", number: 7 } }],
    // An open question: its card, where it is answered.
    ["waiting", { kind: "question", ref: { account: "fj", repo: "me/app", number: 7 } }],
    // Given up on, or waiting for a machine: "Asked of me" lists it with its ways out.
    ["stuck", { kind: "questions" }],
    // The rest: the issue's sheet on the repo page.
    ["blocked", { kind: "repo", key: "fj/me/app", focus: { kind: "item", number: 7 } }],
    ["failing", { kind: "repo", key: "fj/me/app", focus: { kind: "item", number: 7 } }],
    ["done", { kind: "repo", key: "fj/me/app", focus: { kind: "item", number: 7 } }],
    ["review", { kind: "repo", key: "fj/me/app", focus: { kind: "item", number: 7 } }],
    ["claimed", { kind: "repo", key: "fj/me/app", focus: { kind: "item", number: 7 } }],
    ["ready", { kind: "repo", key: "fj/me/app", focus: { kind: "item", number: 7 } }],
  ])("%s", (state, target) => {
    expect(lineTarget(PLACE, 7, state)).toEqual(target);
  });

  it('"+n more" opens the repository with its list in view', () => {
    expect(lineTarget(PLACE, null, null)).toEqual({
      kind: "repo",
      key: "fj/me/app",
      focus: { kind: "list" },
    });
  });
});

describe("openLine and lineShown: the line stays marked while its page shows", () => {
  it("opens a working issue's session on the repo page and marks the line", () => {
    const { nav: n, state } = nav();
    const target = lineTarget(PLACE, 7, "working");
    openLine(target, LINE, n);
    expect(state().view).toBe("repo");
    expect(state().repo).toBe("fj/me/app");
    expect(state().repoFocus).toEqual({ kind: "session", number: 7 });
    expect(state().line).toEqual(LINE);
    // Not marked until the page shows the session …
    expect(lineShown(target, state())).toBe(false);
    const shown = reduce(state(), { type: "repoShown", shown: { kind: "session", number: 7 } });
    expect(lineShown(target, shown)).toBe(true);
    // … or, with the worker gone, the issue's sheet in its place.
    const sheet = reduce(state(), { type: "repoShown", shown: { kind: "item", number: 7 } });
    expect(lineShown(target, sheet)).toBe(true);
    // Back to the page's start, another session, or one's own session: no longer marked.
    expect(lineShown(target, reduce(shown, { type: "repoShown", shown: null }))).toBe(false);
    const other = reduce(shown, { type: "repoShown", shown: { kind: "session", number: 8 } });
    expect(lineShown(target, other)).toBe(false);
    expect(lineShown(target, reduce(shown, { type: "repoShown", shown: { kind: "own" } }))).toBe(
      false,
    );
  });

  it("opens an open question's card over the view it came from", () => {
    const start = reduce(INITIAL, { type: "repo", key: "fj/me/other" });
    const { nav: n, state } = nav(start);
    const target = lineTarget(PLACE, 7, "waiting");
    openLine(target, LINE, n);
    expect(state().view).toBe("detail");
    expect(state().selected).toEqual({ account: "fj", repo: "me/app", number: 7 });
    expect(state().line).toEqual(LINE);
    expect(lineShown(target, state())).toBe(true);
    // Back leads to where the person was.
    const back = reduce(state(), { type: "back" });
    expect(back.view).toBe("repo");
    expect(back.repo).toBe("fj/me/other");
    expect(lineShown(target, back)).toBe(false);
  });

  it('opens "Asked of me" for a stuck issue', () => {
    const { nav: n, state } = nav();
    const target = lineTarget(PLACE, 7, "stuck");
    openLine(target, LINE, n);
    expect(state().view).toBe("questions");
    expect(state().line).toEqual(LINE);
    expect(lineShown(target, state())).toBe(true);
    expect(lineShown(target, reduce(state(), { type: "tab", tab: "home" }))).toBe(false);
  });

  it("opens a blocked issue's sheet and keeps it marked while the sheet shows", () => {
    const { nav: n, state } = nav();
    const target = lineTarget(PLACE, 7, "blocked");
    openLine(target, LINE, n);
    expect(state().repoFocus).toEqual({ kind: "item", number: 7 });
    const shown = reduce(state(), { type: "repoShown", shown: { kind: "item", number: 7 } });
    expect(lineShown(target, shown)).toBe(true);
  });

  it('marks "+n more" while the repo page shows its start', () => {
    const { nav: n, state } = nav();
    const more: LineRef = { ...LINE, number: null };
    const target = lineTarget(PLACE, null, null);
    openLine(target, more, n);
    expect(state().repoFocus).toEqual({ kind: "list" });
    expect(lineShown(target, state())).toBe(true);
    const sheet = reduce(state(), { type: "repoShown", shown: { kind: "item", number: 3 } });
    expect(lineShown(target, sheet)).toBe(false);
    // Another repository: not this line's page.
    expect(lineShown(target, reduce(state(), { type: "repo", key: "fj/me/other" }))).toBe(false);
  });

  it("lets go of the line when a tab or a repo opens without one", () => {
    const { nav: n, state } = nav();
    openLine(lineTarget(PLACE, 7, "working"), LINE, n);
    expect(reduce(state(), { type: "tab", tab: "home" }).line).toBeNull();
    expect(reduce(state(), { type: "repo", key: "fj/me/app" }).line).toBeNull();
    expect(reduce(state(), { type: "board", page: "work" }).line).toBeNull();
  });

  it("takes the focus once and reports what shows without a new state for the same", () => {
    const { nav: n, state } = nav();
    openLine(lineTarget(PLACE, 7, "working"), LINE, n);
    const taken = reduce(state(), { type: "repoFocusTaken" });
    expect(taken.repoFocus).toBeNull();
    const shown = reduce(taken, { type: "repoShown", shown: { kind: "session", number: 7 } });
    expect(reduce(shown, { type: "repoShown", shown: { kind: "session", number: 7 } })).toBe(shown);
    expect(reduce(shown, { type: "repoShown", shown: { kind: "item", number: 7 } })).not.toBe(
      shown,
    );
  });
});
