// The view the app opens on (#881), kept in this device's local storage. The app opens on the
// start page; only a repository the user was working in is reopened on top of it, so a start never
// lands on a list that changed meanwhile. The subpage of "All repositories" is kept, so that tab
// shows the subpage used last. A question sheet or the settings lie over a place and are not
// reopened. Pure apart from the guarded storage access.

import type { BoardPage, RouterState } from "./router";

/** What is kept of the router state. */
export interface SavedView {
  /** The subpage "All repositories" opens on. */
  readonly page: BoardPage;
  /** `account/owner/name` of the repository view shown last, or `null` for none. */
  readonly repo: string | null;
}

const KEY = "gitoodo.lastView";

const PAGES: readonly BoardPage[] = ["sessions", "now", "work", "pulls", "release", "distribution"];

/**
 * Where a page of earlier versions lives now (#933): "Control" held the merge gates, now on
 * Issues; the forge log of "Activity" moved to the status page, so its place is the default page.
 * The statistics ("Overview") are the start page now, so "All repositories" opens on its default.
 * "In progress" (`now`) stays a page of direct mode; orchestrator mode shows its default instead.
 */
const LEGACY_PAGES: Readonly<Record<string, BoardPage>> = {
  control: "work",
  activity: "sessions",
  overview: "sessions",
};

/** The page a kept page name opens: itself, its new place, or the default page. */
export function legacyBoardPage(page: unknown): BoardPage {
  if (PAGES.includes(page as BoardPage)) return page as BoardPage;
  return typeof page === "string" && Object.hasOwn(LEGACY_PAGES, page)
    ? (LEGACY_PAGES[page] ?? "sessions")
    : "sessions";
}

/** The place to keep for `state`: the repository view only while it is shown or underneath. */
export function savedViewOf(
  state: Pick<RouterState, "view" | "trail" | "repo" | "board">,
): SavedView {
  const inRepo = state.view === "repo" || state.trail.includes("repo");
  return { page: state.board.page, repo: inRepo ? state.repo : null };
}

/** Reads a kept view; anything unknown or damaged is dropped field by field. */
export function parseSavedView(raw: string | null): SavedView | null {
  if (raw === null) return null;
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  // Earlier versions also kept the tab; the start page took its place, so it is ignored.
  const { page, repo } = value as Record<string, unknown>;
  return {
    page: legacyBoardPage(page),
    repo: typeof repo === "string" && repo !== "" ? repo : null,
  };
}

/**
 * The start state for a kept view: the start page with the kept subpage of "All repositories",
 * and the repository view on top if one was shown last (Back leads to the start page).
 */
export function restoreView(initial: RouterState, saved: SavedView | null): RouterState {
  if (saved === null) return initial;
  const board = { ...initial.board, page: saved.page };
  return saved.repo === null
    ? { ...initial, view: "home", tab: "home", board }
    : { ...initial, view: "repo", tab: "home", repo: saved.repo, board };
}

export function loadSavedView(): SavedView | null {
  try {
    return parseSavedView(window.localStorage.getItem(KEY));
  } catch {
    return null;
  }
}

export function storeSavedView(view: SavedView): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(view));
  } catch {
    // Private mode or full storage: the app opens on the start page next time.
  }
}
