// Popover navigation: which view is shown and which question is selected.
// Views read and change it through `useRouter()`; there is no URL routing in the popover.

import { createContext, use, useEffect, useMemo, useReducer, type ReactNode } from "react";
import { loadSavedView, restoreView, savedViewOf, storeSavedView } from "./lastView";
import type { AgentKind, Readiness } from "../core/types";
import { openReplaceToken } from "./replaceToken";

/**
 * Top-level views. `home` is the start page (the statistics overview, opened by the wordmark),
 * `dashboard` "All repositories" (#880), `questions` "Asked of me"; `chat` exists only in
 * orchestrator mode (#379). `home` is no entry of the tab list: the wordmark in the header leads
 * there. `visibleTabs` decides which tabs the shell lists.
 */
export type TabView = "home" | "dashboard" | "questions" | "chat";
/** Views that cover the tab content: a pushed page with a way back. */
export type PageView = "detail" | "settings" | "repos" | "repo" | "repoSettings";
export type View = TabView | PageView;

const PAGE_VIEWS: ReadonlySet<View> = new Set<View>([
  "detail",
  "settings",
  "repos",
  "repo",
  "repoSettings",
]);

export function isPageView(view: View): view is PageView {
  return PAGE_VIEWS.has(view);
}

/**
 * Subpages of "All repositories" (#729, #880, #933). Orchestrator mode: `sessions` (the default),
 * `work` (Issues) and `release`. Direct mode: `now` (what needs you and what moves, the default),
 * `work` and `pulls`. src/views/dashboard/boardPages.ts decides which are reachable; the pages
 * "In progress", "Activity" and "Control" of earlier versions are gone, and the statistics
 * ("Overview") became the start page (`legacyBoardPage` in lastView.ts leads a kept page to its
 * new place).
 */
export type BoardPage = "sessions" | "now" | "work" | "pulls" | "release" | "distribution";

/**
 * A filter a deep link sets on the subpage it opens. On Work: issues whose pull request fails its
 * checks (`failing`), whose merge is held or vetoed (`held`), a set of readiness states (direct
 * mode has none and ignores them), or one repository (`repo`, opened from its repo page). On Pull
 * requests: failing pull requests that belong to no issue (`failing-unlinked`, the overview tile's
 * second line).
 */
export type LinkFilter =
  | "failing"
  | "failing-unlinked"
  | "held"
  | { readonly states: readonly Readiness[] }
  | { readonly repo: { readonly account: string; readonly fullName: string } };

/** Options of a deep link into the board. */
export interface BoardLink {
  /** The filter to start with; replaces the filters the page had. */
  readonly filter?: LinkFilter;
}

/** How many board subpages Back and Forward remember. */
const BOARD_HISTORY = 20;

/**
 * The board subpage with its own history (#729): Back and Forward walk the subpages the user
 * visited, like a browser. `request` counts deliberate switches, so the board moves focus to the
 * subpage heading only after one, never on mount.
 */
interface BoardState {
  readonly page: BoardPage;
  readonly back: readonly BoardPage[];
  readonly forward: readonly BoardPage[];
  readonly request: number;
  /**
   * The Work filter of the last deep link, until the board view took it over. Not part of the
   * history: Back and Forward walk the pages and leave the filters as they are.
   */
  readonly filter: LinkFilter | null;
}

/** One repository's settings (#926): its account, `owner/name` and a section to open at. */
interface RepoSettingsRef {
  readonly account: string;
  readonly repo: string;
  readonly section: string | null;
}

/**
 * What the repo page should bring up as soon as it shows, until it took it: an issue or pull
 * request in its sheet (a click on a notification, #939), the session of the worker on an issue
 * opened large (the same as Enter on its tile; an issue without a running worker opens in its
 * sheet instead), the list of its issues and pull requests in view, or its dialog for a new task.
 */
export type RepoFocus =
  | { readonly kind: "item"; readonly number: number }
  | { readonly kind: "session"; readonly number: number }
  | { readonly kind: "list" }
  /** The dialog "New task" (#1570, from the jump palette). */
  | { readonly kind: "newTask" };

/**
 * What the repo page shows on top of its start: a worker's session opened large, one of the
 * person's own sessions opened large, or an issue's sheet.
 */
export type RepoShown =
  | { readonly kind: "item"; readonly number: number }
  | { readonly kind: "session"; readonly number: number }
  | { readonly kind: "own" };

/**
 * One line under a repository in the sidebar tree, opened from there: the tree row it stands
 * under (`r:<key>` or `fav:<key>`), the repo key and the issue number, `null` for "+n more".
 */
export interface LineRef {
  readonly row: string;
  readonly repo: string;
  readonly number: number | null;
}

/** Identifies one question issue across accounts. */
export interface ItemRef {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
}

export interface RouterState {
  readonly view: View;
  /** Tab to return to once the trail of pages is empty. */
  readonly tab: TabView;
  /**
   * Pages under the current one, oldest first: Back returns to the last, then to the tab. A page
   * opened again cuts the trail back to it, so the trail never holds a view twice.
   */
  readonly trail: readonly PageView[];
  /** Repo key (`account/owner/name`) of the repo page and the sidebar selection, if any. */
  readonly repo: string | null;
  /** What the repo page should bring up as soon as it shows ([`RepoFocus`]), until it took it. */
  readonly repoFocus: RepoFocus | null;
  /** What the repo page shows on top of its start, as it reports it; `null` for its start. */
  readonly repoShown: RepoShown | null;
  /**
   * The sidebar line opened last: it stays marked while what it opened shows (the sidebar checks
   * that). Opening a tab or a repo without a line lets go of it.
   */
  readonly line: LineRef | null;
  /**
   * The repository whose settings show (#926), with the section to scroll to, if any. Repository
   * settings are a page of the repository, not of the app settings.
   */
  readonly repoSettings: RepoSettingsRef | null;
  /** Last opened item; the list keeps it highlighted after returning. */
  readonly selected: ItemRef | null;
  /** Account the settings should focus (error bar "Beheben"), if any. */
  readonly settingsAccount: string | null;
  /** Settings sub-page to open directly (the support ask's main action), if any. */
  readonly settingsPage: SettingsPage | null;
  /**
   * Counts the requests to open settings, so asking for the same page again (the status bar's
   * version while the settings show another page) still navigates there.
   */
  readonly settingsRequest: number;
  /**
   * Counts the requests to open a repo or a navigation entry (#947): opening the one already shown
   * again returns it to its start (a session opened large closes, the page scrolls to the top).
   */
  readonly navRequest: number;
  /** The board's subpage and its history; kept for the whole session across tab switches. */
  readonly board: BoardState;
}

/**
 * A part of Settings → Storage a link scrolls to (#1809): `disk` the bar of what fills the disk,
 * `reserve` the "Für dich frei halten" field (focused), `repo-build` the removal of the build
 * output of the user's repositories (focused, it asks before it removes).
 */
export type StorageSection = "disk" | "reserve" | "repo-build";

/**
 * `setup`: the setup assistant, opened right after an onboarding that chose orchestrator (#569).
 * `skill`: the agent skill page, from the empty "Fragen an mich" (#714).
 * `about`: "Über Gitoodo", from the status bar version, the app menu and the help menu.
 */
export type SettingsPage =
  | "support"
  | "setup"
  | "skill"
  | "about"
  | "hosts"
  /** Settings → Storage: what fills the disk (#970, from the disk warning). */
  | "storage"
  /** Settings → Storage scrolled to one part (a build that does not fit, #1809). */
  | `storage:${StorageSection}`
  /** Settings → AI agents → Prompt library (#1820, from "Manage library" in the picker). */
  | "prompts"
  /** Settings → Dispatcher with the trusted authors in view (#916). */
  | "trusted-authors"
  /** Settings → Coding agents with the workers' agents in view (#963, #2206). */
  | "worker-agents"
  /** Settings → AI with triage's daily limit in view (#1471, from a used-up budget). */
  | "triage"
  /** Settings → AI with triage's own rules for all repositories in view (from a repository). */
  | "triage-rules"
  /** Settings → AI with one agent's monthly budget in view (#2373, from a budget stop). */
  | `budget:${AgentKind}`
  /** Settings → General scrolled to autostart (#1218, from a failed start-at-sign-in entry). */
  | "autostart"
  /** Settings → Shortcut (#1380, from an invalid or taken shortcut at the start). */
  | "shortcut"
  /** Settings → Permissions (#2790, from the Full Disk Access hint and its notification). */
  | "permissions"
  /** A new project (#1653), from the sidebar; back returns to where it was opened. */
  | "new-project"
  /** Settings → Phone (#1836, from the phone entries in the top bar and the status bar). */
  | "mobile"
  /** Settings → Phone with a pairing started, while no phone is paired yet (#1836). */
  | "mobile-pair"
  /**
   * One settings entry, from a hit of the jump palette (#1570): `entry:<id>` or
   * `entry:<id>:<section>` (`entryLink` in src/views/settings/structure.ts).
   */
  | `entry:${string}`;

type Action =
  | { readonly type: "tab"; readonly tab: TabView }
  | { readonly type: "detail"; readonly item: ItemRef }
  | {
      readonly type: "settings";
      readonly account: string | null;
      readonly page: SettingsPage | null;
    }
  | {
      readonly type: "repo";
      readonly key: string;
      readonly focus?: RepoFocus;
      /** The sidebar line this was opened from. */
      readonly line?: LineRef;
    }
  /** The repo page brought up the pending focus. */
  | { readonly type: "repoFocusTaken" }
  /** The repo page reports what it shows on top of its start. */
  | { readonly type: "repoShown"; readonly shown: RepoShown | null }
  /** Marks the sidebar line the current view was opened from. */
  | { readonly type: "line"; readonly line: LineRef | null }
  | { readonly type: "repos" }
  | { readonly type: "repoSettings"; readonly target: RepoSettingsRef }
  | { readonly type: "back" }
  /** Opens the board on `page` from anywhere (deep link); a new step in the subpage history. */
  | { readonly type: "board"; readonly page: BoardPage; readonly filter?: LinkFilter }
  /** The board view applied the pending Work filter. */
  | { readonly type: "boardFilterTaken" }
  /** One step back or forward in the board's subpage history; nothing when there is none. */
  | { readonly type: "boardHistory"; readonly direction: "back" | "forward" };

/** The trail when `next` opens on top of `state.view`. */
function pushTrail(state: RouterState, next: PageView): readonly PageView[] {
  const at = state.trail.indexOf(next);
  if (at >= 0) return state.trail.slice(0, at);
  if (state.view === next || !isPageView(state.view)) return state.trail;
  return [...state.trail, state.view];
}

/** The board state after `page` was chosen: the old page becomes a Back step, Forward is cut. */
function boardTo(board: BoardState, page: BoardPage, filter: LinkFilter | null): BoardState {
  if (page === board.page) return { ...board, request: board.request + 1, filter };
  return {
    page,
    back: [...board.back, board.page].slice(-BOARD_HISTORY),
    forward: [],
    request: board.request + 1,
    filter,
  };
}

/** One step through the board history, or the same state when that side is empty. */
function boardStep(board: BoardState, direction: "back" | "forward"): BoardState {
  const from = direction === "back" ? board.back : board.forward;
  const page = from.at(-1);
  if (page === undefined) return board;
  const rest = from.slice(0, -1);
  const other = [...(direction === "back" ? board.forward : board.back), board.page];
  return direction === "back"
    ? { page, back: rest, forward: other, request: board.request + 1, filter: board.filter }
    : { page, back: other, forward: rest, request: board.request + 1, filter: board.filter };
}

/** Exported for the click-path tests; views use `useRouter()`. */
export function reduce(state: RouterState, action: Action): RouterState {
  switch (action.type) {
    case "tab":
      return {
        ...state,
        view: action.tab,
        tab: action.tab,
        trail: [],
        repo: null,
        line: null,
        navRequest: state.navRequest + 1,
      };
    case "detail":
      return { ...state, view: "detail", trail: pushTrail(state, "detail"), selected: action.item };
    case "settings":
      return {
        ...state,
        view: "settings",
        trail: pushTrail(state, "settings"),
        settingsAccount: action.account,
        settingsPage: action.page,
        settingsRequest: state.settingsRequest + 1,
      };
    case "repo":
      return {
        ...state,
        view: "repo",
        trail: pushTrail(state, "repo"),
        repo: action.key,
        navRequest: state.navRequest + 1,
        repoFocus: action.focus ?? null,
        line: action.line ?? null,
      };
    case "repoFocusTaken":
      return state.repoFocus === null ? state : { ...state, repoFocus: null };
    case "repoShown":
      return sameShown(state.repoShown, action.shown)
        ? state
        : { ...state, repoShown: action.shown };
    case "line":
      return state.line === action.line ? state : { ...state, line: action.line };
    case "repos":
      return { ...state, view: "repos", trail: pushTrail(state, "repos") };
    case "repoSettings":
      return {
        ...state,
        view: "repoSettings",
        trail: pushTrail(state, "repoSettings"),
        // The sidebar marks the repository whose settings show.
        repo: `${action.target.account}/${action.target.repo}`,
        repoSettings: action.target,
        navRequest: state.navRequest + 1,
      };
    case "board":
      return {
        ...state,
        view: "dashboard",
        tab: "dashboard",
        trail: [],
        repo: null,
        line: null,
        navRequest: state.navRequest + 1,
        board: boardTo(state.board, action.page, action.filter ?? null),
      };
    case "boardFilterTaken":
      return state.board.filter === null
        ? state
        : { ...state, board: { ...state.board, filter: null } };
    case "boardHistory": {
      const board = boardStep(state.board, action.direction);
      return board === state.board ? state : { ...state, board };
    }
    case "back": {
      const view = state.trail.at(-1) ?? state.tab;
      return {
        ...state,
        view,
        trail: state.trail.slice(0, -1),
        // The sidebar keeps marking the repo only while its page is in reach.
        repo: inRepo(view) || state.trail.slice(0, -1).some(inRepo) ? state.repo : null,
        settingsAccount: null,
        settingsPage: null,
      };
    }
  }
}

function sameShown(a: RepoShown | null, b: RepoShown | null): boolean {
  if (a === null || b === null) return a === b;
  if (a.kind === "own" || b.kind === "own") return a.kind === b.kind;
  return a.kind === b.kind && a.number === b.number;
}

/** Pages that belong to one repository, so the sidebar keeps it marked. */
function inRepo(view: View): boolean {
  return view === "repo" || view === "repoSettings";
}

/** Where Back leads from the current page: the last page of the trail, else the tab. */
export function backTarget(state: Pick<RouterState, "trail" | "tab">): View {
  return state.trail.at(-1) ?? state.tab;
}

/**
 * The state the detail sheet lies over (#478): the question detail opens as a sheet on top of the
 * view it came from, which stays mounted and keeps its navigation. For any other view the state
 * itself.
 */
export function baseView(
  state: Pick<RouterState, "view" | "tab" | "trail">,
): Pick<RouterState, "view" | "tab" | "trail"> {
  if (state.view !== "detail") return { view: state.view, tab: state.tab, trail: state.trail };
  return { view: backTarget(state), tab: state.tab, trail: state.trail.slice(0, -1) };
}

/**
 * The navigation entry shown as current, or `null` for none (#478). A tab view marks itself.
 * Settings and the compact tab bar hide the navigation, so nothing is marked. A repo page, the
 * repo list and everything opened from them are not the tab's own view: marking the tab there made
 * "Overview" look like it showed one repo, so no entry is marked and the sidebar marks the repo
 * instead. Activating any entry always lands on its own view (`tab` resets trail and repo), so the
 * marked entry and the view it opens never disagree. Other pages (a question opened from a list)
 * keep the tab they came from marked.
 */
export function highlightedTab(
  state: Pick<RouterState, "view" | "tab" | "trail">,
  nav: "tabs" | "rail" | "sidebar",
): TabView | null {
  if (!isPageView(state.view)) return state.view;
  if (state.view === "settings" || nav === "tabs") return null;
  const inRepos = (view: View) => inRepo(view) || view === "repos";
  if (inRepos(state.view) || state.trail.some(inRepos)) return null;
  return state.tab;
}

export const INITIAL: RouterState = {
  view: "home",
  tab: "home",
  trail: [],
  repo: null,
  repoFocus: null,
  repoShown: null,
  line: null,
  repoSettings: null,
  selected: null,
  settingsAccount: null,
  settingsPage: null,
  settingsRequest: 0,
  navRequest: 0,
  board: { page: "sessions", back: [], forward: [], request: 0, filter: null },
};

interface Router extends RouterState {
  showTab: (tab: TabView) => void;
  openDetail: (item: ItemRef) => void;
  openSettings: (account?: string) => void;
  /** Settings on one page (`SettingsPage`), e.g. an entry the jump palette found (#1570). */
  openSettingsAt: (page: SettingsPage) => void;
  openSupport: () => void;
  /** Settings on the agent skill page (#714). */
  openSkill: () => void;
  /** Settings on the hosts page, where a missing `host:` target is set up (#735). */
  openHosts: () => void;
  /** Settings → Storage, from the disk warning (#970), scrolled to `section` if given. */
  openStorage: (section?: StorageSection) => void;
  /** Settings → Prompt library (#1820), from the prompt picker. */
  openPrompts: () => void;
  /** Settings → Dispatcher, scrolled to the trusted authors (#916, from an approval card). */
  openTrustedAuthors: () => void;
  /** Settings → Coding agents, scrolled to the workers' agents and their shares (#963, #2206). */
  openWorkerAgents: () => void;
  /** Settings → AI, scrolled to triage's daily limit (#1471). */
  openTriage: () => void;
  /** Settings → AI, scrolled to triage's built-in and own rules for all repositories. */
  openTriageRules: () => void;
  /** A new project with its local folder (#1653), from the sidebar. */
  openNewProject: () => void;
  /** Settings → General, scrolled to autostart (#1218, from the start-up error bar). */
  openAutostart: () => void;
  /** Settings → Shortcut (#1380, from the start-up error bar). */
  openShortcut: () => void;
  /** "Über Gitoodo": version, commit, build time, licence and links. */
  openAbout: () => void;
  /** Settings → Phone (#1836); `pair` starts a pairing there at once. */
  openPhone: (pair: boolean) => void;
  /** "Token ersetzen …" for `account`, a dialog over the current view. */
  openRenew: (account: string) => void;
  /**
   * The page of one repo (`account/owner/name`); with `item`, that issue or pull request opens on
   * it (#939).
   */
  openRepo: (key: string, item?: number) => void;
  /**
   * The page of one repo with `focus` brought up; `line` is the sidebar line it was opened from,
   * marked while the focus shows.
   */
  openRepoAt: (key: string, focus: RepoFocus, line?: LineRef) => void;
  /** The repo page brought up `repoFocus`; clears it so returning to the page does not again. */
  takeRepoFocus: () => void;
  /** The repo page reports what it shows on top of its start (`null`: its start). */
  showRepoShown: (shown: RepoShown | null) => void;
  /** Marks the sidebar line the view just opened came from (`null`: none). */
  markLine: (line: LineRef | null) => void;
  /** The repo list as a page, where no sidebar shows it (compact, medium). */
  openRepos: () => void;
  /** One repository's settings (#926), opened at `section` if given. */
  openRepoSettings: (account: string, repo: string, section?: string) => void;
  back: () => void;
  /**
   * The board on one of its subpages (#729), from anywhere; `link.filter` opens Work narrowed,
   * e.g. `showBoard("work", { filter: "failing" })`.
   */
  showBoard: (page: BoardPage, link?: BoardLink) => void;
  /** The board view took over `board.filter`; clears it so a later mount does not apply it again. */
  takeBoardFilter: () => void;
  /** One step back or forward through the visited board subpages. */
  boardHistory: (direction: "back" | "forward") => void;
}

const RouterContext = createContext<Router | null>(null);

/**
 * The state the app starts in: the start page, or the repository shown last (#881), or the
 * settings page the onboarding hands over to.
 */
export function initialState(start: SettingsPage | null): RouterState {
  return start === null
    ? restoreView(INITIAL, loadSavedView())
    : reduce(INITIAL, { type: "settings", account: null, page: start });
}

export function RouterProvider({
  children,
  start = null,
}: {
  readonly children: ReactNode;
  /** Settings page to open first, for the hand-over from the onboarding. */
  readonly start?: SettingsPage | null;
}) {
  const [state, dispatch] = useReducer(reduce, start, initialState);
  // Keep the place shown, so the next start opens it again (#881).
  const { page, repo } = savedViewOf(state);
  useEffect(() => {
    storeSavedView({ page, repo });
  }, [page, repo]);
  const router = useMemo<Router>(
    () => ({
      ...state,
      showTab: (tab) => {
        dispatch({ type: "tab", tab });
      },
      openDetail: (item) => {
        dispatch({ type: "detail", item });
      },
      openSettings: (account) => {
        dispatch({ type: "settings", account: account ?? null, page: null });
      },
      openSettingsAt: (page) => {
        dispatch({ type: "settings", account: null, page });
      },
      openSupport: () => {
        dispatch({ type: "settings", account: null, page: "support" });
      },
      openSkill: () => {
        dispatch({ type: "settings", account: null, page: "skill" });
      },
      openHosts: () => {
        dispatch({ type: "settings", account: null, page: "hosts" });
      },
      openStorage: (section) => {
        dispatch({
          type: "settings",
          account: null,
          page: section === undefined ? "storage" : `storage:${section}`,
        });
      },
      openPrompts: () => {
        dispatch({ type: "settings", account: null, page: "prompts" });
      },
      openTrustedAuthors: () => {
        dispatch({ type: "settings", account: null, page: "trusted-authors" });
      },
      openWorkerAgents: () => {
        dispatch({ type: "settings", account: null, page: "worker-agents" });
      },
      openTriage: () => {
        dispatch({ type: "settings", account: null, page: "triage" });
      },
      openTriageRules: () => {
        dispatch({ type: "settings", account: null, page: "triage-rules" });
      },
      openAutostart: () => {
        dispatch({ type: "settings", account: null, page: "autostart" });
      },
      openShortcut: () => {
        dispatch({ type: "settings", account: null, page: "shortcut" });
      },
      openNewProject: () => {
        dispatch({ type: "settings", account: null, page: "new-project" });
      },
      openAbout: () => {
        dispatch({ type: "settings", account: null, page: "about" });
      },
      openPhone: (pair) => {
        dispatch({ type: "settings", account: null, page: pair ? "mobile-pair" : "mobile" });
      },
      openRenew: (account) => {
        openReplaceToken({ account });
      },
      openRepo: (key, item) => {
        dispatch(
          item === undefined
            ? { type: "repo", key }
            : { type: "repo", key, focus: { kind: "item", number: item } },
        );
      },
      openRepoAt: (key, focus, line) => {
        dispatch(
          line === undefined ? { type: "repo", key, focus } : { type: "repo", key, focus, line },
        );
      },
      takeRepoFocus: () => {
        dispatch({ type: "repoFocusTaken" });
      },
      showRepoShown: (shown) => {
        dispatch({ type: "repoShown", shown });
      },
      markLine: (line) => {
        dispatch({ type: "line", line });
      },
      openRepos: () => {
        dispatch({ type: "repos" });
      },
      openRepoSettings: (account, repo, section) => {
        dispatch({ type: "repoSettings", target: { account, repo, section: section ?? null } });
      },
      back: () => {
        dispatch({ type: "back" });
      },
      showBoard: (page, link) => {
        dispatch(
          link?.filter === undefined
            ? { type: "board", page }
            : { type: "board", page, filter: link.filter },
        );
      },
      takeBoardFilter: () => {
        dispatch({ type: "boardFilterTaken" });
      },
      boardHistory: (direction) => {
        dispatch({ type: "boardHistory", direction });
      },
    }),
    [state],
  );
  return <RouterContext value={router}>{children}</RouterContext>;
}

export function useRouter(): Router {
  const router = use(RouterContext);
  if (router === null) throw new Error("useRouter outside RouterProvider");
  return router;
}

export function sameItem(a: ItemRef | null, b: ItemRef): boolean {
  return a !== null && a.account === b.account && a.repo === b.repo && a.number === b.number;
}
