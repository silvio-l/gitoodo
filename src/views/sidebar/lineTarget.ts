// Where a line under a repository in the sidebar tree leads. Pure: maps the line's state
// to a page, opens it through the router's own calls and says whether that page still shows, so
// the line stays marked exactly as long as what it opened.

import type {
  ItemRef,
  LineRef,
  RepoFocus,
  RepoShown,
  RouterState,
  TabView,
} from "../../state/router";
import { sameItem } from "../../state/router";
import type { IssueState } from "./repoActivity";

/** The repository a line stands under. */
export interface LinePlace {
  /** `account/owner/name`. */
  readonly key: string;
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
}

/**
 * What a line opens:
 * - `repo`: the repository page with a session opened large (`working`), an issue in its sheet
 *   (blocked, failing, just done) or its list of issues and pull requests in view ("+n more");
 * - `question`: the question's card, where it is answered (`waiting`);
 * - `questions`: "Asked of me", which lists an issue the autopilot gave up on or one that waits
 *   for a machine with its ways out (`stuck`).
 */
export type LineTarget =
  | { readonly kind: "repo"; readonly key: string; readonly focus: RepoFocus }
  | { readonly kind: "question"; readonly ref: ItemRef }
  | { readonly kind: "questions" };

/** The target of an issue line in `state`, or of the "+n more" line (`state` `null`). */
export function lineTarget(
  place: LinePlace,
  number: number | null,
  state: IssueState | null,
): LineTarget {
  if (number === null || state === null) {
    return { kind: "repo", key: place.key, focus: { kind: "list" } };
  }
  switch (state) {
    case "working":
      return { kind: "repo", key: place.key, focus: { kind: "session", number } };
    case "waiting":
      return { kind: "question", ref: { account: place.account, repo: place.repo, number } };
    case "stuck":
      return { kind: "questions" };
    case "blocked":
    case "failing":
    case "review":
    case "claimed":
    case "ready":
    case "done":
      return { kind: "repo", key: place.key, focus: { kind: "item", number } };
  }
}

/** The router calls a line needs. */
export interface LineNavigation {
  readonly openRepoAt: (key: string, focus: RepoFocus, line?: LineRef) => void;
  readonly openDetail: (item: ItemRef) => void;
  readonly showTab: (tab: TabView) => void;
  readonly markLine: (line: LineRef | null) => void;
}

/** Opens `target` and marks `line` as the one it came from. */
export function openLine(target: LineTarget, line: LineRef, nav: LineNavigation): void {
  switch (target.kind) {
    case "repo":
      nav.openRepoAt(target.key, target.focus, line);
      return;
    case "question":
      // The card lies over the view it came from, like the row's "needs you" mark opens it.
      nav.openDetail(target.ref);
      nav.markLine(line);
      return;
    case "questions":
      nav.showTab("questions");
      nav.markLine(line);
  }
}

/** The part of the router state that says what shows. */
export type ShownState = Pick<RouterState, "view" | "repo" | "repoShown" | "selected">;

/** `target` shows in `state`: its line stays marked. */
export function lineShown(target: LineTarget, state: ShownState): boolean {
  switch (target.kind) {
    case "question":
      return state.view === "detail" && sameItem(state.selected, target.ref);
    case "questions":
      return state.view === "questions";
    case "repo":
      return (
        state.view === "repo" &&
        state.repo === target.key &&
        repoShows(target.focus, state.repoShown)
      );
  }
}

/** The repo page shows `focus`: the session large, the issue's sheet or its start. */
function repoShows(focus: RepoFocus, shown: RepoShown | null): boolean {
  if (focus.kind === "list" || focus.kind === "newTask") return shown === null;
  // The issue's session or its sheet: a session without a running worker opens the sheet
  // instead, and a worker that ends keeps its last screen; either way the line stays marked.
  return shown !== null && shown.kind !== "own" && shown.number === focus.number;
}
