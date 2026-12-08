// Repository sidebar (#492, #478, #758): pinned favourites on top, then the user groups, then
// the remaining repos by owner, with search, filters and sort. One primary action ("New group")
// and "Collapse all" in the head; everything else lives on the rows (star, actions menu, drag and
// drop, keys). A flat ARIA tree with roving focus: Up/Down/Home/End move, Left/Right fold, Enter
// opens, Alt+Up/Down reorders, F marks a favourite, M moves to a group, F2 renames, * opens a
// whole level, Delete removes a group; Alt-click folds or opens a whole level. Everything starts
// folded; a repo folds only when issues stand under it. Rows show a line icon and the name; a repo's state
// (#877: autopilot on, or paused once it worked) appears as a quiet marker plus its accessible name;
// a repo that never worked carries none.
// Live work status (#723, #740): one state mark per issue; after a repo's name only what needs
// the user (a question or an issue the autopilot gave up on), as a control that opens it. Only a
// worker the dispatcher lists turns; the issues themselves stand indented under their repo as
// tree items of their own: the arrows reach them, a click or Enter opens what each is
// about (`lineTarget.ts`), and the one opened stays marked while its page shows. Dragging uses
// pointer events (#724): the webview's native drag and drop is taken by the desktop shell and
// never reaches the page.

import { openInquiry } from "../overview/inquiryOpener";
import {
  isHalted,
  maxWorkersOf,
  needsBulkConfirm,
  showsHalted,
  useControlState,
} from "../../state/halt";
import { BulkActivateDialog } from "../shell/BulkActivateDialog";
import { searchInputProps } from "../../ui/searchInput";
import {
  memo,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type CSSProperties,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import { useReleaseAssign } from "../dashboard/ReleaseAssign";
import {
  SORT_MODES,
  canNest,
  childGroups,
  createGroup,
  deleteGroup,
  groupAndDescendants,
  groupOf,
  groupPath,
  moveGroupBy,
  moveRepo,
  nestGroup,
  parentOf,
  placeGroup,
  placeRepo,
  renameGroup,
  repoKey,
  restoreGroup,
  setSort,
  type GroupsModel,
  type RepoInfo,
  type RepoState,
  type SortMode,
} from "../../core/repoGroups";
import {
  formatAge,
  formatDateTime,
  formatEarlier,
  formatElapsed,
  t,
  tp,
  useLanguage,
  type MessageKey,
} from "../../i18n";
import type { Freshness } from "../../state/loading";
import { useRouter } from "../../state/router";
import { AgentIcon } from "../../ui/AgentIcon";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Icon, type IconName } from "../../ui/Icon";
import { NeedsYouMark } from "../../ui/NeedsYouMark";
import { blockadeReasonText } from "../overview/BlockadeNotice";
import { WorkingMark } from "../../ui/WorkingMark";
import { Input } from "../../ui/Input";
import { listStep, type ListStep } from "../../ui/listNav";
import { matchShortcut } from "../../ui/shortcuts";
import {
  activityOf,
  agentName,
  indicatorOf,
  needsTarget,
  STATE_HELP,
  STATE_TEXT as ISSUE_TEXT,
  type IssueState,
  type NeedsTarget,
  sumActivity,
  workAnnouncement,
  type RepoActivity,
  type WorkLine,
  type WorkerTrack,
} from "./repoActivity";
import {
  ALL_OPEN,
  FAVORITES_FOLD,
  FILTERS_OPEN_KEY,
  allFolds,
  chosenCount,
  filterOptions,
  flagOptions,
  isBranch,
  isOpen,
  listFilterShown,
  loadItem,
  ownerCollapseId,
  parseFiltersOpen,
  parentIndex,
  planDrop,
  repoSiblings,
  repoStep,
  saveItem,
  siblingFolds,
  subjectOf,
  toggleFilter,
  visibleRows,
  type DragSubject,
  type DropPlan,
  type FlagFilter,
  type MoveStep,
  type RowMarks,
  type SidebarRow,
} from "./sidebarModel";
import {
  placeFavorite,
  putFavorite,
  showAgain,
  toggleFavorite,
  toggleHidden,
} from "./sidebarPrefs";
import { lineShown, lineTarget, openLine } from "./lineTarget";
import { focusBack, lineId, lineIdsOf, lineKey, lineRow, shownLines, stepFrom } from "./lineNav";
import { openRepoRemove } from "../repoRemove/store";
import type { RepoWorkspace } from "./useRepoWorkspace";
import { Placeholders } from "./Placeholders";
import { RepoName } from "../../ui/RepoName";
import { focusLost } from "../../ui/focusRescue";
import { loadLock } from "../../ui/loadLock";
import { currentOpener } from "../../ui/modalDialog";
import "./RepoSidebar.css";
import { menuRoom, menuTopLimit, visibleArea } from "../../ui/panelFit";
import type { RepoWeight } from "../../core/api";
import {
  WEIGHT_LEVELS,
  changeRepoWeight,
  changeReposWeight,
  groupWeightState,
  weightOf,
} from "../../state/repoWeight";
import {
  type ActiveStatus,
  activeStatus,
  activeStatusText,
  announceRepoNote,
  grantRepoAccess,
  missingWorkerAccess,
  retryRepoPoll,
  switchReposWork,
  switchRepoWork,
  shownRepoState,
  workAction,
  type WorkerAccessProblem,
} from "../../state/repoWork";
import {
  NO_PICK,
  bulkPlan,
  clickMode,
  clickPick,
  extendPick,
  isMulti,
  movePlan,
  pickAll,
  pickedGroup,
  prunePick,
  rowSelected,
  type BulkPlan,
  type ClickMode,
  type Pick,
} from "./multiSelect";

/** ⌘ picks single repos on macOS, Ctrl elsewhere (Ctrl-click is the context menu on a Mac). */
const MAC = typeof navigator !== "undefined" && navigator.userAgent.includes("Mac");
const MOD_NAME = MAC ? "⌘" : "Ctrl";
/** The Alt key is ⌥ (Option) on macOS. */
const ALT_NAME = MAC ? "⌥" : "Alt";

export interface RepoSidebarProps {
  readonly initialFocusId?: string | null;
  readonly workspace: RepoWorkspace;
  /** Repo key (`account/owner/name`) shown in the main area, marked as selected. */
  readonly selectedKey?: string | null;
  readonly onOpenRepo: (key: string) => void;
  /** Opens the repository's own settings (#926), from the row's menu. */
  readonly onOpenSettings?: (account: string, repo: string) => void;
  /** An issue line was opened (its id): the narrow layout's Back returns the focus to it. */
  readonly onOpenLine?: (lineId: string) => void;
}

const SORT_TEXT: Readonly<Record<SortMode, MessageKey>> = {
  manual: "overview.sortManual",
  alphabetical: "overview.sortAlphabetical",
  activity: "overview.sortActivity",
};

const STATE_TEXT: Readonly<Record<RepoState, MessageKey>> = {
  // One switch (#877): on or paused; a repo that never worked reads as paused.
  off: "settings.repoHidden",
  observed: "overview.statePaused",
  paused: "overview.statePaused",
  active: "settings.repoAutopilotOn",
};

const WEIGHT_TEXT: Readonly<Record<RepoWeight, MessageKey>> = {
  high: "weight.high",
  normal: "weight.normal",
  low: "weight.low",
};

const WEIGHT_ICON: Readonly<Partial<Record<RepoWeight, IconName>>> = {
  high: "arrowUp",
  low: "arrowDown",
};

const MENU_ITEM_SELECTOR =
  '[role="menuitem"]:not([aria-disabled="true"]), [role="menuitemradio"]:not([aria-disabled="true"])';

const STEP_KEYS: Readonly<Record<string, ListStep>> = {
  ArrowDown: "list.next",
  ArrowUp: "list.prev",
  Home: "list.first",
  End: "list.last",
};

/**
 * Test id fragment of a row: `favorites`, `group-g1`, `owner-<account>/<owner>`,
 * `repo-<account>/<owner>/<name>`; a favourite's copy in the favourites is `fav-<key>`.
 */
const rowTestId = (row: SidebarRow): string =>
  row.kind === "favorites"
    ? "favorites"
    : row.kind === "group"
      ? `group-${row.groupId}`
      : row.kind === "owner"
        ? `owner-${row.account}/${row.owner}`
        : row.favorite
          ? `fav-${row.repo.key}`
          : `repo-${row.repo.key}`;

/** Full name of a row for announcements and menus: a repo always with its owner. */
const rowName = (row: SidebarRow, accounts: ReadonlyMap<string, string>): string =>
  row.kind === "favorites"
    ? t("overview.favorites")
    : row.kind === "group"
      ? row.name
      : row.kind === "owner"
        ? row.owner || (accounts.get(row.account) ?? row.account)
        : row.repo.fullName;

const FLAG_TEXT: Readonly<Record<FlagFilter, MessageKey>> = {
  favorites: "overview.filterFavorites",
  work: "overview.filterWork",
  showHidden: "overview.filterHidden",
};

interface MenuState {
  readonly rowId: string;
  /** Opened with M: focus starts on the first "Move to" target. */
  readonly moveOnly: boolean;
}

/** The pointer travels this far before a press becomes a drag (a shorter move is a click). */
const DRAG_SLOP_PX = 5;
/** Auto-scroll starts this close to the scroll area's top or bottom edge. */
const SCROLL_EDGE_PX = 36;
/** Space a context menu keeps to the end of the visible list. */
const MENU_GAP = 8;

interface Press {
  readonly pointerId: number;
  readonly x: number;
  readonly y: number;
  readonly subject: DragSubject;
  readonly rowId: string;
}

/** The nearest ancestor that scrolls vertically, else the page. */
function scrollParent(el: HTMLElement | null): HTMLElement | null {
  for (let node = el?.parentElement ?? null; node !== null; node = node.parentElement) {
    const { overflowY } = getComputedStyle(node);
    if ((overflowY === "auto" || overflowY === "scroll") && node.scrollHeight > node.clientHeight)
      return node;
  }
  return document.scrollingElement instanceof HTMLElement ? document.scrollingElement : null;
}

/** Repos under each node (favourites, group, owner), for the summary a folded node shows. */
function branchRepos(allRows: readonly SidebarRow[]): Map<string, readonly RepoInfo[]> {
  const out = new Map<string, RepoInfo[]>();
  // The open nodes above the current row; a nested group's repos count for every group above.
  const stack: SidebarRow[] = [];
  for (const row of allRows) {
    while (stack.length > 0 && (stack[stack.length - 1]?.level ?? 0) >= row.level) stack.pop();
    if (row.kind !== "repo") {
      out.set(row.id, []);
      stack.push(row);
    } else {
      for (const node of stack) out.get(node.id)?.push(row.repo);
    }
  }
  return out;
}

export function RepoSidebar({
  workspace,
  selectedKey = null,
  initialFocusId = null,
  onOpenRepo,
  onOpenSettings,
  onOpenLine,
}: RepoSidebarProps) {
  useLanguage();
  // While everything is stopped every working repo reads "Stopped" (the emergency stop).
  const control = useControlState();
  const halted = isHalted(control);
  // The app mode the overview's tiles read too (#1048): in direct mode no row claims an autopilot.
  const orchestrator = workspace.orchestrator;
  // Switching on many repos at once asks first (count, parallel worker limit).
  const [confirmKeys, setConfirmKeys] = useState<readonly string[] | null>(null);
  const { tree, model, filters, repos, fold, prefs, update, setFilters, clearFilters } = workspace;
  const { toggleCollapsed, setFolds, updatePrefs, accountLabels, activity, now } = workspace;
  const uid = useId();
  // The "needs you" mark of a row opens what needs the user (#740), like the counters do.
  const router = useRouter();
  const { openDetail, showTab, openRepoAt, markLine } = router;
  const openNeeds = useCallback(
    (target: NeedsTarget) => {
      switch (target.kind) {
        case "question":
          openDetail(target.ref);
          return;
        case "questions":
          showTab("questions");
      }
    },
    [openDetail, showTab],
  );
  const hiddenSet = useMemo(() => new Set(prefs.hidden), [prefs.hidden]);
  // Repos with issue lines under them: only those fold (#758).
  const work = useMemo(
    () => new Set([...activity].filter(([, a]) => a.lines.length > 0).map(([key]) => key)),
    [activity],
  );
  const marks = useMemo<RowMarks>(
    () => ({
      favorites: prefs.favorites,
      hidden: hiddenSet,
      showHidden: filters.showHidden,
      work,
      sort: model.sort,
    }),
    [prefs.favorites, hiddenSet, filters.showHidden, work, model.sort],
  );
  const rows = useMemo(
    () => visibleRows(tree, (id, node) => isOpen(fold, id, node), marks),
    [tree, fold, marks],
  );
  const allRows = useMemo(() => visibleRows(tree, ALL_OPEN, marks), [tree, marks]);
  const [rawPick, setRawPick] = useState<Pick>(NO_PICK);
  const repoByKey = useMemo(() => new Map(repos.map((r) => [r.key, r])), [repos]);
  const knownKeys = useMemo(
    () => new Set([...repoByKey.keys(), ...model.groups.map((g) => `g:${g.id}`)]),
    [repoByKey, model.groups],
  );
  const pick = useMemo(() => prunePick(rawPick, knownKeys), [rawPick, knownKeys]);
  const multi = isMulti(pick);
  const starredSet = useMemo(() => new Set(prefs.favorites), [prefs.favorites]);
  /** Picked groups (#337): their repos, also those of the groups inside, count for the switch. */
  const pickedGroups = useMemo(
    () => pick.keys.map(pickedGroup).filter((g): g is string => g !== null),
    [pick.keys],
  );
  const bulk: BulkPlan | null = useMemo(() => {
    if (!multi) return null;
    const own = pick.keys.filter((k) => pickedGroup(k) === null);
    const inside = new Set(pickedGroups.flatMap((id) => groupAndDescendants(model, id)));
    const held = model.groups.filter((g) => inside.has(g.id)).flatMap((g) => g.repos);
    const work = [...new Set([...own, ...held])].filter((k) => repoByKey.has(k));
    const stateOf = (k: string) => shownRepoState(repoByKey.get(k)?.state, orchestrator);
    return bulkPlan(work, stateOf, starredSet, own);
  }, [multi, pick.keys, pickedGroups, model, repoByKey, starredSet, orchestrator]);
  const options = useMemo(() => filterOptions(repos), [repos]);
  const flags = flagOptions(filters, {
    favorites: prefs.favorites.length,
    hidden: prefs.hidden.length,
  });
  const manual = model.sort === "manual";
  const anyOpen = rows.some((r) => isBranch(r) && r.expanded);

  const [focusId, setFocusId] = useState<string | null>(initialFocusId);
  // The repo row focused last: where a repo listed twice keeps its mark while the focus is on a
  // section or group header (#948).
  const [repoFocus, setRepoFocus] = useState<string | null>(() =>
    initialFocusId === null ? null : (lineRow(initialFocusId) ?? initialFocusId),
  );
  // A line counts for the repo row it stands under.
  const focusRepoRow = focusId === null ? null : (lineRow(focusId) ?? focusId);
  const repoRowFocused =
    focusRepoRow !== null && (focusRepoRow.startsWith("r:") || focusRepoRow.startsWith("fav:"));
  if (repoRowFocused && focusRepoRow !== repoFocus) setRepoFocus(focusRepoRow);
  const [creating, setCreating] = useState(false);
  /** The group a new group goes into ("New group inside", #337); `null` at the top level. */
  const [createIn, setCreateIn] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  // Closed by default (#1810); the header still counts the chosen filters. Opening or closing
  // it is remembered.
  const [filtersOpen, setFiltersOpen] = useState(() =>
    parseFiltersOpen(loadItem(FILTERS_OPEN_KEY)),
  );
  const [announcement, setAnnouncement] = useState("");
  const [workNews, setWorkNews] = useState("");
  const [drag, setDrag] = useState<DragSubject | null>(null);
  const [drop, setDrop] = useState<DropPlan | null>(null);

  const listRef = useRef<HTMLUListElement>(null);
  const pendingFocus = useRef<string | null>(initialFocusId);

  // ---- Live work status (#723) ----

  // What an active repo does when no worker shows it: waits for ready issues, or its last poll
  // failed (#337). Keyed by repo key; repos without a note are missing.
  const activeNotes = useMemo(() => {
    const out = new Map<string, Exclude<ActiveStatus, null>>();
    const byKey = new Map(workspace.readModel.map((r) => [repoKey(r.account_id, r.full_name), r]));
    for (const info of repos) {
      const repo = byKey.get(info.key);
      const status = activeStatus(
        shownRepoState(info.state, orchestrator),
        repo?.issues ?? [],
        repo?.poll_error,
        repo?.poll_problem,
      );
      if (status !== null) out.set(info.key, status);
    }
    return out;
  }, [workspace.readModel, repos, orchestrator]);

  const branches = useMemo(() => branchRepos(allRows), [allRows]);
  const rowActivity = useCallback(
    (row: SidebarRow): RepoActivity | null => {
      if (row.kind === "repo") return activityOf(activity, row.repo.key);
      // An open node shows its repos one by one; a folded one sums them up.
      if (row.expanded) return null;
      const list = branches.get(row.id) ?? [];
      return sumActivity(list.map((r) => activityOf(activity, r.key)));
    },
    [activity, branches],
  );
  // Announce only when work starts or ends, once; never on the first answer after opening.
  const lastTrack = useRef<WorkerTrack>(workspace.workers);
  useEffect(() => {
    const prev = lastTrack.current;
    lastTrack.current = workspace.workers;
    const byKey = new Map(repos.map((r) => [r.key, r.fullName]));
    const news = workAnnouncement(prev, workspace.workers, (k) => byKey.get(k) ?? k);
    if (news !== "") setWorkNews(news);
  }, [workspace.workers, repos]);

  // A repo listed twice (favourites and its group) is marked once (#948): in the row it was opened
  // from (the repo row focused last), else where it shows first.
  const isOpenRepo = (r: SidebarRow): boolean => r.kind === "repo" && r.repo.key === selectedKey;
  const selectedRowId =
    selectedKey === null
      ? null
      : ((rows.find((r) => r.id === repoFocus && isOpenRepo(r)) ?? rows.find(isOpenRepo))?.id ??
        null);

  // The issue lines under the open repos: what each row shows, in the order the arrows
  // walk them, rows and lines together.
  const rowLines = useCallback(
    (row: SidebarRow): readonly WorkLine[] =>
      row.kind === "repo" && row.expanded ? activityOf(activity, row.repo.key).lines : [],
    [activity],
  );
  const navIds = useMemo(
    () => rows.flatMap((row) => [row.id, ...lineIdsOf(row.id, rowLines(row))]),
    [rows, rowLines],
  );

  // The line opened last stays marked while what it opened shows: under the row it was
  // opened from, else under the first row of its repo.
  const openedLine = router.line;
  const markedLine = useMemo(() => {
    if (openedLine === null) return null;
    const row =
      rows.find((r) => r.id === openedLine.row) ??
      rows.find((r) => r.kind === "repo" && r.repo.key === openedLine.repo);
    if (row?.kind !== "repo") return null;
    const lines = rowLines(row);
    const line =
      openedLine.number === null ? null : lines.find((l) => l.number === openedLine.number);
    if (openedLine.number !== null && line === undefined) return null;
    const place = { key: row.repo.key, account: row.repo.account, repo: row.repo.fullName };
    const target = lineTarget(place, openedLine.number, line?.state ?? null);
    const id = lineId(row.id, openedLine.number);
    return lineShown(target, router) && navIds.includes(id) ? id : null;
  }, [openedLine, rows, rowLines, router, navIds]);

  // The roving tab stop: the focused row or line if still shown, else the marked line, the
  // selected row or the first row.
  const current =
    (focusId !== null && navIds.includes(focusId) ? focusId : null) ??
    markedLine ??
    rows.find((r) => r.kind === "repo" && r.repo.key === selectedKey)?.id ??
    rows[0]?.id;

  useLayoutEffect(() => {
    const id = pendingFocus.current;
    if (id === null) return;
    pendingFocus.current = null;
    const find = (target: string) => {
      const key = CSS.escape(target);
      return (
        listRef.current?.querySelector<HTMLElement>(
          `[data-row-id="${key}"], [data-line-id="${key}"]`,
        ) ?? null
      );
    };
    const target = focusBack(id, (t) => find(t) !== null);
    if (target !== null) find(target)?.focus();
  });

  const focusRow = useCallback((id: string) => {
    pendingFocus.current = id;
    setFocusId(id);
  }, []);

  const change = useCallback(
    (fn: (m: GroupsModel) => GroupsModel, message: string, refocus?: string) => {
      update(fn);
      setAnnouncement(message);
      if (refocus !== undefined) focusRow(refocus);
    },
    [update, focusRow],
  );

  const moveRepoTo = useCallback(
    (key: string, name: string, groupId: string | null, index?: number) => {
      const group =
        groupId === null
          ? t("overview.ungrouped")
          : (model.groups.find((g) => g.id === groupId)?.name ?? "");
      change(
        (m) => moveRepo(m, key, groupId, index),
        t("overview.movedTo", { name, group }),
        `r:${key}`,
      );
      // Open the node the repo lands in, so the focus can follow it.
      const info = repos.find((r) => r.key === key);
      if (groupId !== null) toggleCollapsed(groupId, true);
      else if (info) toggleCollapsed(ownerCollapseId(info), true);
    },
    [change, model.groups, repos, toggleCollapsed],
  );

  const switchToFree = useCallback(() => {
    update((m) => setSort(m, "manual"));
    setAnnouncement(t("overview.freeArranged"));
  }, [update]);

  // The favourites are a shortcut list: the repo keeps its own row, so the focus stays on it.
  const toggleFav = useCallback(
    (repo: RepoInfo) => {
      const was = prefs.favorites.includes(repo.key);
      updatePrefs((p) => toggleFavorite(p, repo.key));
      const name = repo.fullName;
      setAnnouncement(t(was ? "overview.favoriteRemoved" : "overview.favoriteAdded", { name }));
      focusRow(`r:${repo.key}`);
    },
    [prefs.favorites, updatePrefs, focusRow],
  );

  // Pause or switch on (#337); the app-wide toast confirms it, a failure is said here.
  // While the repos' states load, the switch would act on the state from earlier (#1692).
  const workLocked = workspace.statesLoading;
  const switchWork = useCallback(
    (repo: RepoInfo) => {
      if (workLocked) {
        setAnnouncement(t("startDialog.lockedWork"));
        return;
      }
      switchRepoWork(repo.account, repo.fullName, repo.state).catch(() => {
        setAnnouncement(t("overview.workFailed", { name: repo.fullName }));
      });
    },
    [workLocked],
  );

  /** All live repository keys currently inside `groupId` and its nested subgroups. */
  const groupRepoKeys = useCallback(
    (groupId: string): readonly string[] => {
      const inside = new Set(groupAndDescendants(model, groupId));
      const held = model.groups.filter((g) => inside.has(g.id)).flatMap((g) => g.repos);
      return [...new Set(held)].filter((k) => repoByKey.has(k));
    },
    [model, repoByKey],
  );

  /** Sets repository or group precedence once immediately without a save button (#2364). */
  const setRowWeight = useCallback(
    (row: SidebarRow, level: RepoWeight) => {
      const levelText = t(WEIGHT_TEXT[level]);
      if (row.kind === "repo") {
        changeRepoWeight(row.repo.account, row.repo.fullName, level).then(
          () => {
            setAnnouncement(
              t("weight.announcedRepo", { name: row.repo.fullName, level: levelText }),
            );
          },
          () => {
            setAnnouncement(t("weight.saveFailed", { name: row.repo.fullName }));
          },
        );
        return;
      }
      if (row.kind !== "group") return;
      const targets = groupRepoKeys(row.groupId).flatMap((k) => {
        const info = repoByKey.get(k);
        return info === undefined ? [] : [{ account: info.account, repo: info.fullName }];
      });
      if (targets.length === 0) return;
      changeReposWeight(targets, level).then(
        (failed) => {
          if (failed.length > 0) {
            setAnnouncement(t("weight.saveFailed", { name: failed.join(", ") }));
          } else {
            setAnnouncement(
              tp("weight.announcedGroup", targets.length, { name: row.name, level: levelText }),
            );
          }
        },
        () => {
          setAnnouncement(t("weight.saveFailed", { name: row.name }));
        },
      );
    },
    [groupRepoKeys, repoByKey],
  );

  // ---- Multi-selection (#337) ----

  /** Sets the pick and says the new count (or that it is gone) to the screen reader. */
  const applyPick = useCallback(
    (next: Pick) => {
      setRawPick(next);
      if (next.keys.length > 1) setAnnouncement(tp("overview.picked", next.keys.length));
      else if (multi) setAnnouncement(t("overview.pickCleared"));
    },
    [multi],
  );

  const onPick = useCallback(
    (rowId: string, mode: ClickMode) => {
      applyPick(clickPick(pick, rows, rowId, mode, selectedKey));
    },
    [applyPick, pick, rows, selectedKey],
  );

  const clearPick = useCallback(() => {
    applyPick({ keys: [], anchor: pick.anchor });
  }, [applyPick, pick.anchor]);

  const runBulkWork = useCallback(
    (action: "pause" | "activate", keys: readonly string[]) => {
      const targets = keys.flatMap((k) => {
        const info = repoByKey.get(k);
        return info ? [{ account: info.account, repo: info.fullName, state: info.state }] : [];
      });
      switchReposWork(targets, action, tp("overview.reposCount", targets.length)).then(
        (failed) => {
          if (failed.length > 0)
            setAnnouncement(t("overview.workFailed", { name: failed.join(", ") }));
        },
        () => undefined,
      );
    },
    [repoByKey],
  );

  const bulkWork = useCallback(
    (action: "pause" | "activate") => {
      if (bulk === null) return;
      if (workLocked) {
        setAnnouncement(t("startDialog.lockedWork"));
        return;
      }
      const keys = action === "pause" ? bulk.pause : bulk.activate;
      if (action === "activate" && needsBulkConfirm(keys.length)) {
        setConfirmKeys(keys);
        return;
      }
      runBulkWork(action, keys);
    },
    [bulk, runBulkWork, workLocked],
  );

  const bulkFavorite = useCallback(() => {
    if (bulk === null) return;
    const star = bulk.star.length > 0;
    const keys = star ? bulk.star : bulk.unstar;
    updatePrefs((p) => keys.reduce((acc, k) => toggleFavorite(acc, k), p));
    setAnnouncement(tp(star ? "overview.bulkFavorited" : "overview.bulkUnfavorited", keys.length));
  }, [bulk, updatePrefs]);

  const bulkMoveTo = useCallback(
    (groupId: string | null) => {
      // A group carries what is inside it: only what does not travel along moves on its own.
      const plan = movePlan(
        pick.keys,
        (g) => parentOf(model, g),
        (k) => groupOf(model, k),
      );
      const groups = plan.groups.filter((g) => canNest(model, g, groupId));
      const count = groups.length + plan.repos.length;
      const group =
        groupId === null
          ? t(plan.repos.length === 0 ? "overview.topLevel" : "overview.ungrouped")
          : groupPath(model, groupId).join(" › ");
      update((m) => {
        const nested = groups.reduce((acc, g) => nestGroup(acc, g, groupId), m);
        return plan.repos.reduce((acc, k) => moveRepo(acc, k, groupId), nested);
      });
      setAnnouncement(
        groups.length === 0
          ? tp("overview.bulkMoved", count, { group })
          : tp("overview.itemsMoved", count, { group }),
      );
      if (groupId !== null) toggleCollapsed(groupId, true);
    },
    [pick.keys, model, update, toggleCollapsed],
  );

  const toggleHide = useCallback(
    (row: SidebarRow) => {
      if (row.kind !== "repo") return;
      const name = row.repo.fullName;
      const was = hiddenSet.has(row.repo.key);
      // A hidden repo leaves the list (unless "show hidden" is on): the focus goes to a neighbour.
      if (!was && !filters.showHidden) {
        const at = rows.indexOf(row);
        const next = rows[at + 1] ?? rows[at - 1];
        if (next) focusRow(next.id);
      }
      updatePrefs((p) => toggleHidden(p, row.repo.key));
      if (was) {
        setAnnouncement(t("overview.shownRepo", { name }));
        return;
      }
      // Sighted users see the repo go: the toast says so and offers the way back, the filter
      // button counts it (#1356). The toast is a live region itself, so it is said only once.
      const key = row.repo.key;
      announceRepoNote(t("overview.hiddenNote", { name }), () => {
        updatePrefs((p) => showAgain(p, key));
        setAnnouncement(t("overview.shownRepo", { name }));
        focusRow(`r:${key}`);
      });
    },
    [hiddenSet, filters.showHidden, rows, updatePrefs, focusRow],
  );

  /** Alt-click and `*`: the whole level of `row` folds or opens. */
  const foldLevel = useCallback(
    (row: SidebarRow, open: boolean) => {
      const ids = siblingFolds(rows, rows.indexOf(row));
      if (ids.length > 0) setFolds(ids, open);
    },
    [rows, setFolds],
  );

  const collapseAll = useCallback(() => {
    setFolds(allFolds(tree, marks), false);
    setAnnouncement(t("overview.collapsedAll"));
    // The focused row may sit inside a node that folds now: keep the focus on its top row.
    const at = rows.findIndex((r) => r.id === focusId);
    let top = at;
    while (top > 0 && (rows[top]?.level ?? 1) > 1) top -= 1;
    const target = rows[top];
    if (target && target.id !== focusId) setFocusId(target.id);
  }, [setFolds, tree, marks, rows, focusId]);

  const step = useCallback(
    (row: SidebarRow, how: MoveStep) => {
      // Say why nothing moves instead of ignoring the key (#337); groups follow the sort too
      // (#1810). The row's menu offers the switch to the free arrangement in one click.
      if ((row.kind === "group" || row.kind === "repo") && !manual) {
        setAnnouncement(t("overview.sortAutoHint"));
        return;
      }
      if (row.kind === "group") {
        // Among the groups next to it, in the group it sits in (#337).
        const id = row.groupId;
        const siblings = childGroups(model, parentOf(model, id));
        const count = siblings.length;
        const from = siblings.findIndex((g) => g.id === id);
        const to =
          how === "first"
            ? 0
            : how === "last"
              ? count - 1
              : Math.max(0, Math.min(count - 1, from + how));
        const target = siblings[to];
        change(
          (m) =>
            how === -1 || how === 1
              ? moveGroupBy(m, id, how)
              : target === undefined || to === from
                ? m
                : placeGroup(m, id, target.id, to > from),
          t("overview.movedPos", { name: row.name, pos: to + 1, count }),
          row.id,
        );
        return;
      }
      if (row.kind !== "repo") return;
      const at = rows.indexOf(row);
      const move = repoStep(rows, at, how);
      const name = row.repo.fullName;
      if (move === null) {
        // Already at the edge: say where it stands, so the key is not silently ignored.
        const siblings = repoSiblings(rows, at);
        const pos = siblings.findIndex((r) => r === row) + 1;
        setAnnouncement(t("overview.movedPos", { name, pos, count: siblings.length }));
        return;
      }
      const key = row.repo.key;
      const message = t("overview.movedPos", { name, pos: move.pos, count: move.count });
      if (row.favorite) {
        // The favourites keep their own order, apart from the lists they come from.
        updatePrefs((p) => placeFavorite(p, key, move.target, move.after));
        setAnnouncement(message);
        focusRow(row.id);
        return;
      }
      change((m) => placeRepo(m, key, move.target, move.after), message, row.id);
    },
    [change, manual, model, rows, updatePrefs, focusRow],
  );

  /**
   * Alt+→ (into, in reading direction) puts a group into the group above it on its level,
   * Alt+← brings it up one level, next to its parent (#337).
   */
  const nestStep = useCallback(
    (row: SidebarRow, into: boolean) => {
      if (row.kind !== "group") return;
      const id = row.groupId;
      const parent = parentOf(model, id);
      if (into) {
        const siblings = childGroups(model, parent);
        const above = siblings[siblings.findIndex((g) => g.id === id) - 1];
        if (above === undefined) {
          setAnnouncement(
            t("overview.movedTo", {
              name: row.name,
              group:
                row.parentId === null
                  ? t("overview.topLevel")
                  : groupPath(model, row.parentId).join(" › "),
            }),
          );
          return;
        }
        change(
          (m) => nestGroup(m, id, above.id),
          t("overview.movedTo", { name: row.name, group: groupPath(model, above.id).join(" › ") }),
          row.id,
        );
        toggleCollapsed(above.id, true);
        return;
      }
      if (parent === null) {
        setAnnouncement(t("overview.movedTo", { name: row.name, group: t("overview.topLevel") }));
        return;
      }
      const grand = parentOf(model, parent);
      change(
        (m) => placeGroup(m, id, parent, true),
        t("overview.movedTo", {
          name: row.name,
          group: grand === null ? t("overview.topLevel") : groupPath(model, grand).join(" › "),
        }),
        row.id,
      );
    },
    [change, model, toggleCollapsed],
  );

  /** "Move to group" on a group: into `parent`, or to the top level with `null`. */
  const moveGroupInto = useCallback(
    (row: SidebarRow, parent: string | null) => {
      if (row.kind !== "group" || !canNest(model, row.groupId, parent)) return;
      const id = row.groupId;
      change(
        (m) => nestGroup(m, id, parent),
        t("overview.movedTo", {
          name: row.name,
          group: parent === null ? t("overview.topLevel") : groupPath(model, parent).join(" › "),
        }),
        row.id,
      );
      if (parent !== null) toggleCollapsed(parent, true);
    },
    [change, model, toggleCollapsed],
  );

  // The last group delete that can still be taken back: by "Undo" in its note or by
  // Cmd/Ctrl+Z in the list (#1355).
  const undoDelete = useRef<(() => void) | null>(null);
  const removeGroup = useCallback(
    (row: SidebarRow) => {
      if (row.kind !== "group") return;
      const id = row.groupId;
      const name = row.name;
      const at = rows.indexOf(row);
      const next = rows.slice(at + 1).find((r) => r.level <= row.level) ?? rows[at - 1];
      // The model the delete ran on, so the undo knows the group's place, parent and content.
      let before = model;
      update((m) => {
        before = m;
        return deleteGroup(m, id);
      });
      if (next !== undefined) focusRow(next.id);
      const undo = () => {
        if (undoDelete.current !== undo) return;
        undoDelete.current = null;
        update((m) => restoreGroup(m, before, id));
        setAnnouncement(t("overview.restored", { name }));
        focusRow(row.id);
      };
      undoDelete.current = undo;
      // The note says it once (it is a live region itself) and offers the way back.
      announceRepoNote(t("overview.deleted", { name }), undo);
    },
    [model, rows, update, focusRow],
  );

  const onKeyDown = useCallback(
    (event: KeyboardEvent<HTMLElement>, row: SidebarRow) => {
      if (event.target !== event.currentTarget) return;
      const at = rows.indexOf(row);
      const plain = !event.altKey && !event.metaKey && !event.ctrlKey;
      const stepKey = STEP_KEYS[event.key];
      const mod = MAC ? event.metaKey : event.ctrlKey;
      // Shift+arrow extends the pick from its anchor (#337).
      if (
        event.shiftKey &&
        !event.altKey &&
        !mod &&
        (event.key === "ArrowUp" || event.key === "ArrowDown")
      ) {
        event.preventDefault();
        const target = rows[listStep(STEP_KEYS[event.key] ?? "list.next", at, rows.length) ?? at];
        if (!target) return;
        focusRow(target.id);
        applyPick(extendPick(pick, rows, row.id, target.id));
        return;
      }
      if (mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "a") {
        event.preventDefault();
        applyPick(pickAll(rows));
        return;
      }
      if (
        mod &&
        !event.altKey &&
        event.key === " " &&
        (row.kind === "repo" || row.kind === "group")
      ) {
        event.preventDefault();
        onPick(row.id, "toggle");
        return;
      }
      if (event.key === "Escape" && multi) {
        // The first Escape lets go of the pick; the next one goes on to the view.
        event.preventDefault();
        event.stopPropagation();
        clearPick();
        return;
      }
      if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
        event.preventDefault();
        // Option+Shift+arrow (Alt+Shift) jumps to the first or last place.
        const up = event.key === "ArrowUp";
        step(row, event.shiftKey ? (up ? "first" : "last") : up ? -1 : 1);
        return;
      }
      if (stepKey !== undefined && plain) {
        event.preventDefault();
        // Rows and the issue lines under open repos, in the order they show.
        const target = stepFrom(navIds, row.id, stepKey);
        if (target !== null) focusRow(target);
        return;
      }
      // Arrows follow the reading direction: "into" is right in LTR and left in RTL.
      const rtl = document.documentElement.dir === "rtl";
      const into = rtl ? "ArrowLeft" : "ArrowRight";
      const out = rtl ? "ArrowRight" : "ArrowLeft";
      if (
        event.altKey &&
        !event.shiftKey &&
        !mod &&
        row.kind === "group" &&
        (event.key === into || event.key === out)
      ) {
        event.preventDefault();
        nestStep(row, event.key === into);
        return;
      }
      if (event.key === into && plain) {
        event.preventDefault();
        if (!isBranch(row)) return;
        const child = rows[at + 1];
        // A repo's children are its issue lines.
        const first = lineIdsOf(row.id, rowLines(row))[0];
        if (!row.expanded) toggleCollapsed(row.collapseId, true);
        else if (first !== undefined) focusRow(first);
        else if (child && child.level > row.level) focusRow(child.id);
        return;
      }
      if (event.key === out && plain) {
        event.preventDefault();
        // Folding works during a search too; it only lasts as long as the search (#758).
        if (isBranch(row) && row.expanded) {
          toggleCollapsed(row.collapseId, false);
          return;
        }
        const parent = parentIndex(rows, at);
        if (parent !== null) focusRow(rows[parent]?.id ?? row.id);
        return;
      }
      if ((event.key === "Enter" || event.key === " ") && plain) {
        event.preventDefault();
        if (row.kind === "repo") onOpenRepo(row.repo.key);
        else toggleCollapsed(row.collapseId);
        return;
      }
      if (
        mod &&
        !event.altKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === "z" &&
        undoDelete.current !== null
      ) {
        event.preventDefault();
        undoDelete.current();
        return;
      }
      if ((event.key === "Delete" || event.key === "Backspace") && plain) {
        if (row.kind !== "group") return;
        event.preventDefault();
        removeGroup(row);
        return;
      }
      if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
        event.preventDefault();
        if (multi && pick.keys.includes(row.kind === "repo" ? row.repo.key : row.id)) {
          setMenu({ rowId: row.id, moveOnly: false });
          return;
        }
        // Owner nodes and the favourites are automatic: nothing to rename, move or delete.
        if (row.kind === "owner" || row.kind === "favorites") return;
        setMenu({ rowId: row.id, moveOnly: false });
        return;
      }
      const id = matchShortcut(event, "sidebar", { mac: false, typing: false });
      if (id === null) return;
      if (id === "sidebar.expandLevel") {
        event.preventDefault();
        foldLevel(row, true);
      } else if (id === "sidebar.rename" && row.kind === "group") {
        event.preventDefault();
        setRenaming(row.groupId);
      } else if (id === "sidebar.move" && (row.kind === "repo" || row.kind === "group")) {
        event.preventDefault();
        setMenu({ rowId: row.id, moveOnly: true });
      } else if (id === "sidebar.favorite" && row.kind === "repo") {
        event.preventDefault();
        if (multi && pick.keys.includes(row.repo.key)) bulkFavorite();
        else toggleFav(row.repo);
      }
    },
    [
      rows,
      navIds,
      rowLines,
      step,
      nestStep,
      focusRow,
      toggleCollapsed,
      onOpenRepo,
      removeGroup,
      foldLevel,
      toggleFav,
      applyPick,
      pick,
      onPick,
      multi,
      clearPick,
      bulkFavorite,
    ],
  );

  // ---- Issue lines ----

  /** Opens what the line is about: `number` `null` is "+n more". */
  const openWorkLine = useCallback(
    (row: SidebarRow, number: number | null) => {
      if (row.kind !== "repo") return;
      const state =
        number === null ? null : (rowLines(row).find((l) => l.number === number)?.state ?? null);
      // A line whose issue left the list since opens the repo's list.
      const place = { key: row.repo.key, account: row.repo.account, repo: row.repo.fullName };
      onOpenLine?.(lineId(row.id, number));
      openLine(
        lineTarget(place, state === null ? null : number, state),
        { row: row.id, repo: row.repo.key, number: state === null ? null : number },
        { openRepoAt, openDetail, showTab, markLine },
      );
    },
    [rowLines, onOpenLine, openRepoAt, openDetail, showTab, markLine],
  );

  const onLineKeyDown = useCallback(
    (event: KeyboardEvent<HTMLElement>, row: SidebarRow, number: number | null) => {
      if (event.target !== event.currentTarget) return;
      const rtl = document.documentElement.dir === "rtl";
      const action = lineKey(event.key, event, rtl, {
        id: lineId(row.id, number),
        rowId: row.id,
        navIds,
      });
      if (action === null) return;
      event.preventDefault();
      if (action.kind === "focus") focusRow(action.id);
      else if (action.kind === "open") openWorkLine(row, number);
    },
    [navIds, focusRow, openWorkLine],
  );

  // ---- Drag and drop (#724) ----
  //
  // Pointer events instead of HTML5 drag and drop: the desktop webviews hand native drags to
  // the shell, so `dragover`/`drop` never fire there. A press becomes a drag after a few pixels;
  // the row under the pointer decides the drop (`planDrop`), a line or a frame shows it, the
  // list scrolls near its edges, and Escape cancels. Touch keeps scrolling; the menu and the
  // keys move rows there.

  const press = useRef<Press | null>(null);
  const plan = useRef<DropPlan | null>(null);
  const pointer = useRef({ x: 0, y: 0 });
  const scrollBox = useRef<HTMLElement | null>(null);
  const scrollFrame = useRef(0);
  const swallowClick = useRef(false);
  const rowsById = useMemo(() => new Map(rows.map((r) => [r.id, r])), [rows]);
  const live = useRef({ rowsById, manual, groups: model.groups });
  useLayoutEffect(() => {
    live.current = { rowsById, manual, groups: model.groups };
  });

  const aim = useCallback((subject: DragSubject, x: number, y: number) => {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-row-id]") ?? null;
    const row =
      el !== null && listRef.current?.contains(el) === true
        ? live.current.rowsById.get(el.dataset["rowId"] ?? "")
        : undefined;
    let next: DropPlan | null = null;
    if (el !== null && row !== undefined) {
      const box = el.getBoundingClientRect();
      const fraction = box.height > 0 ? (y - box.top) / box.height : 0;
      next = planDrop(subject, row, fraction, live.current);
    }
    plan.current = next;
    setDrop((cur) =>
      cur?.rowId === next?.rowId && cur?.where === next?.where && cur?.action === next?.action
        ? cur
        : next,
    );
  }, []);

  const stopDrag = useCallback(() => {
    press.current = null;
    plan.current = null;
    cancelAnimationFrame(scrollFrame.current);
    scrollFrame.current = 0;
    setDrag(null);
    setDrop(null);
  }, []);

  const runDrop = useCallback(
    (subject: DragSubject, target: DropPlan | null) => {
      if (target === null) return;
      const action = target.action;
      if (action.kind === "auto-sorted") {
        setAnnouncement(t("overview.sortAutoHint"));
        return;
      }
      if (action.kind === "group-into") {
        change(
          (m) => nestGroup(m, action.id, action.parent),
          t("overview.movedTo", {
            name: subject.name,
            group: groupPath(model, action.parent).join(" › "),
          }),
          `g:${action.id}`,
        );
        toggleCollapsed(action.parent, true);
        return;
      }
      if (action.kind === "group-place") {
        const next = placeGroup(model, action.id, action.target, action.after);
        const parent = parentOf(next, action.id);
        const siblings = childGroups(next, parent);
        change(
          () => next,
          parent === parentOf(model, action.id)
            ? t("overview.movedPos", {
                name: subject.name,
                pos: siblings.findIndex((g) => g.id === action.id) + 1,
                count: siblings.length,
              })
            : t("overview.movedTo", {
                name: subject.name,
                group:
                  parent === null ? t("overview.topLevel") : groupPath(next, parent).join(" › "),
              }),
          `g:${action.id}`,
        );
        return;
      }
      if (action.kind === "repo-into") {
        moveRepoTo(action.key, subject.name, action.groupId);
        return;
      }
      if (action.kind === "fav-place") {
        const { key, target: next, after } = action;
        updatePrefs((p) => putFavorite(p, key, next, after));
        if (subject.kind === "repo" && !subject.starred) {
          setAnnouncement(t("overview.favoriteAdded", { name: subject.name }));
        } else {
          const shown = rows
            .filter(
              (r): r is Extract<SidebarRow, { kind: "repo" }> =>
                r.kind === "repo" && r.favorite && r.repo.key !== key,
            )
            .map((r) => r.repo.key);
          const at = next === null ? -1 : shown.indexOf(next);
          const pos = at < 0 ? shown.length + 1 : at + (after ? 2 : 1);
          setAnnouncement(
            t("overview.movedPos", { name: subject.name, pos, count: shown.length + 1 }),
          );
        }
        toggleCollapsed(FAVORITES_FOLD, true);
        focusRow(`fav:${key}`);
        return;
      }
      const targetRow = rowsById.get(target.rowId);
      const fromGroup = subject.kind === "repo" ? subject.groupId : null;
      const toGroup = targetRow?.kind === "repo" ? targetRow.groupId : null;
      if (fromGroup !== toGroup) {
        // Into another list at a place: say where it landed, like "Move to".
        const group =
          toGroup === null
            ? t("overview.ungrouped")
            : (model.groups.find((g) => g.id === toGroup)?.name ?? "");
        change(
          (m) => placeRepo(m, action.key, action.target, action.after),
          t("overview.movedTo", { name: subject.name, group }),
          `r:${action.key}`,
        );
        return;
      }
      const at = targetRow ? rows.indexOf(targetRow) : -1;
      const siblings = repoSiblings(rows, at).filter((r) => r.repo.key !== action.key);
      const pos = siblings.findIndex((r) => r.repo.key === action.target) + (action.after ? 2 : 1);
      change(
        (m) => placeRepo(m, action.key, action.target, action.after),
        t("overview.movedPos", { name: subject.name, pos, count: siblings.length + 1 }),
        `r:${action.key}`,
      );
    },
    [change, model, moveRepoTo, rows, rowsById, updatePrefs, toggleCollapsed, focusRow],
  );

  // Mirror the result count (or the empty state) of a search/filter into the status region,
  // debounced so typing does not announce every keystroke (#1354).
  const filterMessage = !tree.filtersActive
    ? ""
    : tree.empty
      ? t("overview.noMatchSide")
      : t("overview.filteredMeta", { shown: tree.shown, total: tree.total });
  const filterMessageSeen = useRef("");
  useEffect(() => {
    if (filterMessage === filterMessageSeen.current) return undefined;
    const timer = window.setTimeout(() => {
      filterMessageSeen.current = filterMessage;
      if (filterMessage !== "") setAnnouncement(filterMessage);
    }, 400);
    return () => {
      window.clearTimeout(timer);
    };
  }, [filterMessage]);

  // While dragging: follow the pointer on the whole window (the pointer may leave the list),
  // scroll near the edges, cancel on Escape.
  useEffect(() => {
    if (drag === null) return undefined;
    const box = scrollBox.current;
    const tick = () => {
      scrollFrame.current = 0;
      if (box === null) return;
      const frame = box.getBoundingClientRect();
      const { y } = pointer.current;
      const top = Math.max(frame.top, 0);
      const bottom = Math.min(frame.bottom, window.innerHeight);
      const speed =
        y < top + SCROLL_EDGE_PX
          ? -Math.ceil((top + SCROLL_EDGE_PX - y) / 3)
          : y > bottom - SCROLL_EDGE_PX
            ? Math.ceil((y - (bottom - SCROLL_EDGE_PX)) / 3)
            : 0;
      if (speed === 0) return;
      box.scrollTop += speed;
      aim(drag, pointer.current.x, pointer.current.y);
      scrollFrame.current = requestAnimationFrame(tick);
    };
    const move = (e: PointerEvent) => {
      pointer.current = { x: e.clientX, y: e.clientY };
      aim(drag, e.clientX, e.clientY);
      if (scrollFrame.current === 0) scrollFrame.current = requestAnimationFrame(tick);
    };
    const up = () => {
      const target = plan.current;
      swallowClick.current = true;
      window.setTimeout(() => {
        swallowClick.current = false;
      }, 0);
      stopDrag();
      runDrop(drag, target);
    };
    const cancel = () => {
      stopDrag();
      setAnnouncement(t("overview.dragCancelled"));
    };
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      cancel();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", key, true);
      cancelAnimationFrame(scrollFrame.current);
      scrollFrame.current = 0;
    };
  }, [drag, aim, stopDrag, runDrop]);

  // Before the drag starts: a press waits for the pointer to travel past the slop.
  const onPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLUListElement>) => {
      if (event.button !== 0 || event.pointerType === "touch" || drag !== null) return;
      const target = event.target as HTMLElement;
      if (target.closest("button, input, form, [data-line-id]") !== null) return;
      const el = target.closest<HTMLElement>("[data-row-id]");
      const row = el ? rowsById.get(el.dataset["rowId"] ?? "") : undefined;
      const subject = row ? subjectOf(row) : null;
      if (!row || subject === null) return;
      press.current = {
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        subject,
        rowId: row.id,
      };
      const watch = (e: PointerEvent) => {
        const p = press.current;
        if (p?.pointerId !== e.pointerId) return;
        if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < DRAG_SLOP_PX) return;
        release();
        scrollBox.current = scrollParent(listRef.current);
        pointer.current = { x: e.clientX, y: e.clientY };
        // A drag selects nothing: the text stays as it is.
        window.getSelection()?.removeAllRanges();
        setDrag(p.subject);
        setAnnouncement(t("overview.dragging", { name: p.subject.name }));
        aim(p.subject, e.clientX, e.clientY);
      };
      const release = () => {
        window.removeEventListener("pointermove", watch);
        window.removeEventListener("pointerup", end);
        window.removeEventListener("pointercancel", end);
      };
      const end = () => {
        release();
        press.current = null;
      };
      window.addEventListener("pointermove", watch);
      window.addEventListener("pointerup", end);
      window.addEventListener("pointercancel", end);
    },
    [drag, rowsById, aim],
  );

  // The click that ends a drag must not open the repo or fold the group under the pointer.
  const onClickCapture = useCallback((event: ReactMouseEvent) => {
    if (!swallowClick.current) return;
    swallowClick.current = false;
    event.preventDefault();
    event.stopPropagation();
  }, []);

  // ---- Group creation and renaming ----

  const submitCreate = (name: string) => {
    let created: string | null = null;
    update((m) => {
      const result = createGroup(m, name, createIn);
      created = result.id;
      return result.model;
    });
    setCreating(false);
    setCreateIn(null);
    if (name.trim() === "") return;
    if (createIn !== null) toggleCollapsed(createIn, true);
    setAnnouncement(t("overview.created", { name: name.trim() }));
    queueMicrotask(() => {
      if (created !== null) focusRow(`g:${created}`);
    });
  };

  const submitRename = (id: string, name: string) => {
    if (name.trim() !== "") update((m) => renameGroup(m, id, name));
    setRenaming(null);
    focusRow(`g:${id}`);
  };

  const menuRow = menu === null ? null : (rows.find((r) => r.id === menu.rowId) ?? null);
  // The menu of a picked repo acts on the whole pick.
  const menuBulk =
    bulk !== null &&
    menuRow !== null &&
    pick.keys.includes(menuRow.kind === "repo" ? menuRow.repo.key : menuRow.id)
      ? bulk
      : null;
  const menuActivity = menuRow === null ? null : rowActivity(menuRow);
  const menuGroupKeys = menuRow?.kind === "group" ? groupRepoKeys(menuRow.groupId) : [];
  const menuWeight: RepoWeight | "mixed" | null =
    menuRow === null
      ? null
      : menuRow.kind === "repo"
        ? weightOf(workspace.weights, menuRow.repo.key)
        : menuRow.kind === "group"
          ? groupWeightState(menuGroupKeys, workspace.weights)
          : null;
  const menuTarget = menuActivity === null ? null : needsTarget(menuActivity);
  const menuNeeds =
    menuTarget === null || menuActivity === null || menu === null
      ? null
      : {
          count: menuActivity.counts.waiting + menuActivity.counts.stuck,
          open: () => {
            setMenu(null);
            openNeeds(menuTarget);
          },
        };
  /** 0-based place among the row's siblings, for the menu's move entries. */
  const placeOf = (row: SidebarRow): Place => {
    if (row.kind === "group") {
      const siblings = childGroups(model, row.parentId);
      return { pos: siblings.findIndex((g) => g.id === row.groupId), count: siblings.length };
    }
    const siblings = repoSiblings(rows, rows.indexOf(row));
    return { pos: siblings.findIndex((r) => r === row), count: siblings.length };
  };
  const closeMenu = useCallback(
    (refocus: boolean) => {
      if (refocus && menu !== null) focusRow(menu.rowId);
      setMenu(null);
    },
    [menu, focusRow],
  );

  const chosen = chosenCount(filters);
  // Before every repo is known, counts and "empty" would be guesses (#940).
  const { progress } = workspace;
  const pendingRepos = useMemo(
    () => [...workspace.freshness.values()].some((f) => f === "pending"),
    [workspace.freshness],
  );
  const unknownRepos = progress.unknownAccounts > 0 && !tree.filtersActive;
  const settling = !progress.complete && (pendingRepos || progress.unknownAccounts > 0);
  const fromEarlier = progress.fromEarlier;
  const earlierTime = workspace.savedAt === null ? "" : formatDateTime(workspace.savedAt);
  const earlierAt =
    workspace.savedAt === null ? "" : formatEarlier(workspace.savedAt, workspace.now);
  const headingId = `${uid}-heading`;
  const hintId = `${uid}-hint`;
  const sortHintId = `${uid}-sort-hint`;
  const onToggleRow = useCallback(
    (rowId: string, alt: boolean) => {
      const row = rowsById.get(rowId);
      if (!row || !isBranch(row)) return;
      if (alt) foldLevel(row, !row.expanded);
      else toggleCollapsed(row.collapseId);
    },
    [rowsById, foldLevel, toggleCollapsed],
  );

  return (
    <nav className="repo-sidebar" aria-labelledby={headingId} data-testid="sidebar">
      <div className="repo-sidebar__head">
        <h2 className="repo-sidebar__title" id={headingId}>
          {t("overview.side")}
          {fromEarlier && (
            // Some rows still show the state from earlier (#940); each updates when its forge answers.
            <span
              className="repo-sidebar__earlier"
              title={t("startup.earlierHint", { time: earlierTime })}
              data-testid="sidebar-earlier"
            >
              {t("startup.earlier", { time: earlierAt })}
            </span>
          )}
        </h2>
        <button
          type="button"
          className="repo-sidebar__icon-button"
          aria-label={t("overview.collapseAll")}
          title={t("overview.collapseAll")}
          // Stays focusable while nothing is open, so a keyboard user does not lose it.
          aria-disabled={!anyOpen || undefined}
          onClick={() => {
            if (anyOpen) collapseAll();
          }}
          data-testid="sidebar-collapse-all"
        >
          <Icon name="collapse" />
        </button>
        <Button
          variant="primary"
          className="repo-sidebar__new"
          onClick={() => {
            setCreateIn(null);
            setCreating(true);
          }}
          aria-expanded={creating}
          data-testid="sidebar-new-group"
        >
          <Icon name="plus" />
          {t("overview.newGroup")}
        </Button>
      </div>
      {/* A new repository with its local folder (#1653), where the repositories are. */}
      <Button
        variant="secondary"
        className="repo-sidebar__new-project"
        title={t("overview.newProjectHint")}
        onClick={() => {
          router.openNewProject();
        }}
        data-testid="sidebar-new-project"
      >
        <Icon name="plus" />
        {t("overview.newProject")}
      </Button>

      {creating && (
        <NameForm
          testId="sidebar-create"
          submitText={t("overview.create")}
          initial=""
          onSubmit={submitCreate}
          onCancel={() => {
            setCreating(false);
            setCreateIn(null);
          }}
        />
      )}

      <div className="repo-sidebar__tools">
        <label className="visually-hidden" htmlFor={`${uid}-search`}>
          {t("overview.search")}
        </label>
        <Input
          id={`${uid}-search`}
          type="search"
          {...searchInputProps}
          placeholder={t("overview.search")}
          value={filters.search}
          onChange={(e) => {
            const search = e.currentTarget.value;
            setFilters((f) => ({ ...f, search }));
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && filters.search !== "") {
              e.preventDefault();
              setFilters((f) => ({ ...f, search: "" }));
            }
          }}
          data-testid="sidebar-search"
        />
        <div className="repo-sidebar__toolrow">
          <button
            type="button"
            className="repo-sidebar__disclosure"
            aria-expanded={filtersOpen}
            aria-controls={`${uid}-filters`}
            onClick={() => {
              const open = !filtersOpen;
              setFiltersOpen(open);
              saveItem(FILTERS_OPEN_KEY, open ? "1" : "0");
            }}
            data-testid="sidebar-filters-toggle"
          >
            <span className="repo-sidebar__caret" aria-hidden="true">
              <Icon name={filtersOpen ? "down" : "chevron"} />
            </span>
            {chosen > 0 ? t("overview.filtersActive", { count: chosen }) : t("overview.filters")}
            {/* Hidden repos are out of sight: the button says how many lie behind it (#1356). */}
            {prefs.hidden.length > 0 && (
              <span className="repo-sidebar__hidden-count" data-testid="sidebar-hidden-count">
                <span aria-hidden="true">·</span>
                {tp("overview.hiddenCount", prefs.hidden.length)}
              </span>
            )}
          </button>
          <label className="repo-sidebar__sort">
            <span className="visually-hidden">{t("overview.sort")}</span>
            {/* The automatic sorts explain themselves to the screen reader only (#758): sighted
                users see the order, and the row menus offer the free arrangement. */}
            {!manual && (
              <span className="visually-hidden" id={sortHintId}>
                {t("overview.sortAutoHint")}
              </span>
            )}
            <select
              className="input repo-sidebar__select"
              aria-describedby={manual ? undefined : sortHintId}
              title={manual ? undefined : t("overview.sortAutoHint")}
              value={model.sort}
              onChange={(e) => {
                const sort = e.currentTarget.value as SortMode;
                update((m) => setSort(m, sort));
              }}
              data-testid="sidebar-sort"
            >
              {SORT_MODES.map((mode) => (
                <option key={mode} value={mode}>
                  {t(SORT_TEXT[mode])}
                </option>
              ))}
            </select>
          </label>
        </div>

        {filtersOpen && (
          <div
            className="repo-sidebar__filters"
            id={`${uid}-filters`}
            data-testid="sidebar-filters"
          >
            {/* Always there ("only with work" always applies), so the panel is never empty. */}
            <fieldset className="repo-filter" data-testid="sidebar-filter-show">
              <legend className="repo-filter__legend">{t("overview.filterShow")}</legend>
              <div className="repo-filter__chips">
                {flags.map((flag) => (
                  <button
                    key={flag}
                    type="button"
                    className="repo-filter__chip"
                    aria-pressed={filters[flag]}
                    onClick={() => {
                      setFilters((f) => ({ ...f, [flag]: !f[flag] }));
                    }}
                    data-testid={`sidebar-filter-show-${flag}`}
                  >
                    {t(FLAG_TEXT[flag])}
                    {flag === "showHidden" && ` (${String(prefs.hidden.length)})`}
                  </button>
                ))}
              </div>
            </fieldset>
            <FilterGroup
              legend={t("overview.filterForge")}
              testId="forge"
              values={options.forges}
              chosen={filters.forges}
              label={(v) => v}
              onToggle={(v) => {
                setFilters((f) => toggleFilter(f, "forges", v));
              }}
            />
            <FilterGroup
              legend={t("overview.filterAccount")}
              testId="account"
              values={options.accounts}
              chosen={filters.accounts}
              label={(v) => accountLabels.get(v) ?? v}
              onToggle={(v) => {
                setFilters((f) => toggleFilter(f, "accounts", v));
              }}
            />
            <FilterGroup
              legend={t("overview.filterOwner")}
              testId="owner"
              values={options.owners}
              chosen={filters.owners}
              label={(v) => v}
              onToggle={(v) => {
                setFilters((f) => toggleFilter(f, "owners", v));
              }}
            />
            <FilterGroup
              legend={t("overview.filterState")}
              testId="state"
              values={options.states}
              chosen={filters.states}
              label={(v) => t(STATE_TEXT[v as RepoState])}
              onToggle={(v) => {
                setFilters((f) => toggleFilter(f, "states", v));
              }}
            />
          </div>
        )}
        {tree.filtersActive && !tree.empty && (
          <p className="repo-sidebar__note repo-sidebar__count" data-testid="sidebar-count">
            <span>{t("overview.filteredMeta", { shown: tree.shown, total: tree.total })}</span>
            <button
              type="button"
              className="repo-sidebar__link"
              onClick={clearFilters}
              data-testid="sidebar-count-clear"
            >
              {t("overview.clearFilters")}
            </button>
          </p>
        )}
      </div>

      {!workspace.loaded ? (
        // Nothing known yet, not even from earlier (#940): the list's shape, calmly shimmering.
        <Placeholders count={6} testId="sidebar-loading" pending />
      ) : tree.empty ? (
        <div className="repo-sidebar__empty" data-testid="sidebar-empty">
          <EmptyState>{t("overview.noMatchSide")}</EmptyState>
          <Button variant="secondary" onClick={clearFilters} data-testid="sidebar-clear-filters">
            {t("overview.clearFilters")}
          </Button>
        </div>
      ) : rows.length === 0 && model.groups.length === 0 && prefs.hidden.length > 0 ? (
        <div className="repo-sidebar__empty" data-testid="sidebar-all-hidden">
          <EmptyState>{t("overview.allHidden")}</EmptyState>
          <Button
            variant="secondary"
            onClick={() => {
              setFilters((f) => ({ ...f, showHidden: true }));
            }}
            data-testid="sidebar-show-hidden"
          >
            {t("overview.filterHidden")}
          </Button>
        </div>
      ) : rows.length === 0 && model.groups.length === 0 && settling ? (
        <Placeholders count={6} testId="sidebar-loading" />
      ) : rows.length === 0 && model.groups.length === 0 ? (
        <EmptyState className="repo-sidebar__empty" data-testid="sidebar-no-repos">
          {t("overview.noRepos")}
        </EmptyState>
      ) : (
        <ul
          ref={listRef}
          className="repo-sidebar__tree"
          role="tree"
          aria-multiselectable="true"
          aria-labelledby={headingId}
          aria-describedby={hintId}
          data-testid="sidebar-tree"
          data-dragging={drag !== null ? drag.kind : undefined}
          onPointerDown={onPointerDown}
          onClickCapture={onClickCapture}
        >
          {rows.map((row, i) =>
            row.kind === "group" && renaming === row.groupId ? (
              // The row being renamed stays a tree item with the form inside: WebKit exposes only
              // the items of a tree, so as "none" (or a group) the form and its focused name field
              // were missing from the accessibility tree (#1598).
              <li
                key={row.id}
                role="treeitem"
                aria-level={row.level}
                aria-selected={false}
                aria-label={`${t("overview.rename")}: ${row.name}`}
                className="repo-sidebar__rename"
                data-testid={`sidebar-rename-row-${row.groupId}`}
              >
                <NameForm
                  testId={`sidebar-rename-${row.groupId}`}
                  submitText={t("overview.save")}
                  initial={row.name}
                  onSubmit={(name) => {
                    submitRename(row.groupId, name);
                  }}
                  onCancel={() => {
                    setRenaming(null);
                    focusRow(row.id);
                  }}
                />
              </li>
            ) : (
              <Row
                key={row.id}
                row={row}
                // Air before each top-level node and before loose repos that follow a node.
                spaced={i > 0 && row.level === 1 && (isBranch(row) || rows[i - 1]?.level !== 1)}
                accountLabel={
                  row.kind === "owner" ? (accountLabels.get(row.account) ?? row.account) : ""
                }
                tabStop={row.id === current}
                tabStopLine={current !== undefined && lineRow(current) === row.id ? current : null}
                markedLine={
                  markedLine !== null && lineRow(markedLine) === row.id ? markedLine : null
                }
                selected={
                  row.kind === "repo" &&
                  (multi
                    ? rowSelected(pick, row.repo.key, selectedKey)
                    : // The marked line is the one selection; its repo frames it.
                      row.id === selectedRowId && markedLine === null)
                }
                picked={
                  multi &&
                  ((row.kind === "repo" && pick.keys.includes(row.repo.key)) ||
                    (row.kind === "group" && pick.keys.includes(row.id)))
                }
                dropAt={drop?.rowId === row.id ? drop.where : null}
                dragged={drag?.rowId === row.id}
                activity={rowActivity(row)}
                activeNote={row.kind === "repo" ? (activeNotes.get(row.repo.key) ?? null) : null}
                halted={halted}
                orchestrator={orchestrator}
                workLocked={workLocked}
                weight={
                  row.kind === "repo" && orchestrator !== false
                    ? weightOf(workspace.weights, row.repo.key)
                    : "normal"
                }
                now={now}
                emptyHint={
                  row.kind === "group" && row.expanded && row.count === 0 && !tree.filtersActive
                }
                freshness={
                  row.kind === "repo" ? (workspace.freshness.get(row.repo.key) ?? null) : null
                }
                settling={settling}
                menuOpen={menu?.rowId === row.id}
                onFocus={setFocusId}
                onKeyDown={onKeyDown}
                onOpenRepo={onOpenRepo}
                onPick={onPick}
                onToggle={onToggleRow}
                onFavorite={toggleFav}
                onWork={switchWork}
                onMenu={(id) => {
                  setMenu({ rowId: id, moveOnly: false });
                }}
                onNeeds={openNeeds}
                onLineFocus={setFocusId}
                onLineKeyDown={onLineKeyDown}
                onLineOpen={openWorkLine}
              />
            ),
          )}
          {unknownRepos && (
            // An account's repos are not listed yet (#940): they show as anonymous placeholders.
            <li role="none" className="repo-sidebar__more" data-testid="sidebar-more">
              <Placeholders count={3} />
            </li>
          )}
        </ul>
      )}
      {/* At the foot of the visible list, so it never covers the picked rows at the top. */}
      {bulk !== null && (
        <PickBar
          count={pick.keys.length}
          plan={bulk}
          groups={pickedGroups.length > 0}
          canMove={model.groups.length > 0}
          workLocked={workLocked}
          onWork={bulkWork}
          onFavorite={bulkFavorite}
          onMove={() => {
            const first = rows.find((r) =>
              pick.keys.includes(r.kind === "repo" ? r.repo.key : r.id),
            );
            if (first) setMenu({ rowId: first.id, moveOnly: true });
          }}
          onClear={clearPick}
        />
      )}

      {/* Sighted users learn on the spot why a reorder will not take while the list sorts itself;
          the screen reader hears it on the drop. Below the list, so no row shifts. */}
      {drag !== null && drop?.action.kind === "auto-sorted" && (
        <p className="repo-sidebar__drag-hint" aria-hidden="true" data-testid="sidebar-drag-hint">
          {t("overview.sortAutoHint")}
        </p>
      )}

      {menuRow !== null && menu !== null && (
        <RowMenu
          // A new mount for the "Move to group" targets, so the focus lands on the first one.
          key={`${menu.rowId}:${String(menu.moveOnly)}`}
          row={menuRow}
          orchestrator={orchestrator}
          workLocked={workLocked}
          name={rowName(menuRow, accountLabels)}
          bulk={menuBulk}
          bulkCount={pick.keys.length}
          pickedGroups={pickedGroups}
          moveOnly={menu.moveOnly}
          groups={model.groups}
          model={model}
          manual={manual}
          place={placeOf(menuRow)}
          onClose={closeMenu}
          onRename={(id) => {
            setMenu(null);
            setRenaming(id);
          }}
          onCreateIn={(id) => {
            setMenu(null);
            setCreateIn(id);
            setCreating(true);
          }}
          onDelete={(row) => {
            setMenu(null);
            removeGroup(row);
          }}
          onStep={(row, how) => {
            setMenu(null);
            step(row, how);
          }}
          onFree={() => {
            setMenu(null);
            switchToFree();
            focusRow(menu.rowId);
          }}
          onMoveMenu={(row) => {
            setMenu({ rowId: row.id, moveOnly: true });
          }}
          onMoveTo={(row, groupId) => {
            setMenu(null);
            if (menuBulk !== null) bulkMoveTo(groupId);
            else if (row.kind === "repo") moveRepoTo(row.repo.key, row.repo.fullName, groupId);
            else if (row.kind === "group") moveGroupInto(row, groupId);
          }}
          onFavorite={(row) => {
            setMenu(null);
            if (menuBulk !== null) bulkFavorite();
            else if (row.kind === "repo") toggleFav(row.repo);
          }}
          onSettings={
            onOpenSettings === undefined
              ? null
              : (row) => {
                  setMenu(null);
                  if (row.kind === "repo") onOpenSettings(row.repo.account, row.repo.fullName);
                }
          }
          pollFailed={
            menuRow.kind === "repo" && activeNotes.get(menuRow.repo.key)?.kind === "failed"
          }
          grantAccess={
            menuRow.kind === "repo"
              ? missingWorkerAccess(activeNotes.get(menuRow.repo.key) ?? null)
              : null
          }
          onGrantAccess={(problem, repo) => {
            setMenu(null);
            focusRow(menu.rowId);
            void grantRepoAccess(problem, repo);
          }}
          onRetry={() => {
            setMenu(null);
            focusRow(menu.rowId);
            retryRepoPoll().catch(() => {
              // Nothing to undo: the next regular poll reads the repo anyway.
            });
          }}
          onBulkWork={(action) => {
            setMenu(null);
            focusRow(menu.rowId);
            bulkWork(action);
          }}
          onBulkRemove={(keys) => {
            setMenu(null);
            focusRow(menu.rowId);
            const targets = keys.flatMap((k) => {
              const r = repoByKey.get(k);
              return r === undefined
                ? []
                : [{ account: r.account, repo: r.fullName, forge: r.kind }];
            });
            // As for one repo: the row has the focus again before the dialog notes its opener.
            requestAnimationFrame(() => {
              openRepoRemove(targets);
            });
          }}
          onHide={(row) => {
            setMenu(null);
            toggleHide(row);
          }}
          onWork={(row) => {
            setMenu(null);
            focusRow(menu.rowId);
            if (row.kind === "repo") switchWork(row.repo);
          }}
          weight={menuWeight}
          groupRepoCount={menuGroupKeys.length}
          onWeight={(row, level) => {
            setMenu(null);
            focusRow(menu.rowId);
            setRowWeight(row, level);
          }}
          needs={menuNeeds}
        />
      )}

      {/* Folded by default, so the list keeps the room; the tree still reads it as its
          description. */}
      <details className="repo-sidebar__keys" data-testid="sidebar-keys">
        <summary className="repo-sidebar__keys-title" data-testid="sidebar-keys-toggle">
          {t("overview.keysTitle")}
        </summary>
        <p className="repo-sidebar__hint" id={hintId} data-testid="sidebar-key-hint">
          {t("overview.keyHint", { mod: MOD_NAME, alt: ALT_NAME })}{" "}
          {t("overview.keyHintNest", { alt: ALT_NAME })}{" "}
          {t("overview.keyHintDelete", { mod: MOD_NAME })} {t("overview.hintContextMenu")}
        </p>
      </details>
      <p className="visually-hidden" role="status" aria-live="polite" data-testid="sidebar-status">
        {announcement}
      </p>
      <p
        className="visually-hidden"
        role="status"
        aria-live="polite"
        data-testid="sidebar-work-status"
      >
        {workNews}
      </p>
      {confirmKeys !== null && (
        <BulkActivateDialog
          count={confirmKeys.length}
          maxWorkers={maxWorkersOf(control)}
          testId="sidebar-bulk-activate"
          onCancel={() => {
            setConfirmKeys(null);
          }}
          onConfirm={() => {
            setConfirmKeys(null);
            runBulkWork("activate", confirmKeys);
          }}
        />
      )}
    </nav>
  );
}

// ---- Row ----

interface RowProps {
  readonly row: SidebarRow;
  /** Extra space before the row: it starts a new top-level block. */
  readonly spaced: boolean;
  /** Display name of an owner row's account (shown when the owner name is ambiguous). */
  readonly accountLabel: string;
  readonly tabStop: boolean;
  /** The line under this row that holds the roving tab stop, if one does. */
  readonly tabStopLine: string | null;
  /** The line under this row opened last, marked while its page shows. */
  readonly markedLine: string | null;
  readonly selected: boolean;
  /** Part of a multi-selection (#337): marked, and the actions act on all of it. */
  readonly picked: boolean;
  /** Drop indicator on this row while dragging: a line before or after it, or a frame. */
  readonly dropAt: DropPlan["where"];
  /** This row is the one being dragged. */
  readonly dragged: boolean;
  /** Live work status (#723); `null` on an open node (its repos show their own). */
  readonly activity: RepoActivity | null;
  /** An active repo's wait or failed poll (#337); `null` where none applies. */
  readonly activeNote: Exclude<ActiveStatus, null> | null;
  /** Everything is stopped (the emergency stop): working repos read "Stopped". */
  readonly halted: boolean;
  /** The app mode (#1048): `false` is direct mode, where no row has an autopilot or its switch. */
  readonly orchestrator: boolean | null;
  /** The repo states still load (#1692): the switch says so instead of acting. */
  readonly workLocked: boolean;
  /** Worker-slot precedence (#2364); only high and low show an arrow in the sidebar. */
  readonly weight: RepoWeight;
  /** Epoch ms, refreshed while the sidebar shows, for the running times. */
  readonly now: number;
  readonly emptyHint: boolean;
  /** A repo's data: fresh, shown from earlier or not known yet (#940); `null` on nodes. */
  readonly freshness: Freshness | null;
  /** The repo list is not complete yet (#940): nodes show no count and no "empty" hint. */
  readonly settling: boolean;
  readonly menuOpen: boolean;
  readonly onFocus: (id: string) => void;
  readonly onKeyDown: (event: KeyboardEvent<HTMLElement>, row: SidebarRow) => void;
  readonly onOpenRepo: (key: string) => void;
  /** Shift-, ⌘- or Ctrl-click (and a plain click) on a repo row. */
  readonly onPick: (rowId: string, mode: ClickMode) => void;
  /** Folds or opens the row; `alt` does so for its whole level. */
  readonly onToggle: (rowId: string, alt: boolean) => void;
  readonly onFavorite: (repo: RepoInfo) => void;
  /** Pauses or switches on the repo (#337). */
  readonly onWork: (repo: RepoInfo) => void;
  readonly onMenu: (rowId: string) => void;
  /** Opens what needs the user, from the row's "needs you" mark. */
  readonly onNeeds: (target: NeedsTarget) => void;
  readonly onLineFocus: (id: string) => void;
  readonly onLineKeyDown: (
    event: KeyboardEvent<HTMLElement>,
    row: SidebarRow,
    number: number | null,
  ) => void;
  /** Opens what an issue line is about; `number` `null` is "+n more". */
  readonly onLineOpen: (row: SidebarRow, number: number | null) => void;
}

const ROW_ICON = {
  favorites: "star",
  group: "folder",
  owner: "owner",
  repo: "repo",
} as const satisfies Readonly<Record<SidebarRow["kind"], IconName>>;

const Row = memo(function Row({
  row,
  spaced,
  accountLabel,
  tabStop,
  tabStopLine,
  markedLine,
  selected,
  picked,
  dropAt,
  dragged,
  activity,
  activeNote,
  halted,
  orchestrator,
  workLocked,
  weight,
  now,
  emptyHint,
  freshness,
  settling,
  menuOpen,
  onFocus,
  onKeyDown,
  onOpenRepo,
  onPick,
  onToggle,
  onFavorite,
  onWork,
  onMenu,
  onNeeds,
  onLineFocus,
  onLineKeyDown,
  onLineOpen,
}: RowProps) {
  const testId = `sidebar-${rowTestId(row)}`;
  const branch = isBranch(row);
  // Owner nodes and the favourites are automatic: no menu, no dragging.
  const movable = row.kind !== "owner" && row.kind !== "favorites";
  const state = row.kind === "repo" ? (shownRepoState(row.repo.state, orchestrator) ?? null) : null;
  const stopped = showsHalted(state, halted);
  const stateText = stopped
    ? t("halt.stateHalted")
    : activeNote !== null
      ? activeStatusText(activeNote)
      : state !== null && state !== "observed"
        ? t(STATE_TEXT[state])
        : null;
  const work = workAction(state ?? undefined);
  const status = activity === null ? null : indicatorOf(activity);
  const statusText = status !== null && status.label !== "" ? status.label : null;
  const needs = activity === null ? null : needsTarget(activity);
  const needsText =
    status !== null && status.needs > 0 ? tp("overview.needsMark", status.needs) : "";
  // A repo's issues stand under it only while it is open (#758).
  const lines = row.kind === "repo" && row.expanded && activity !== null ? activity.lines : [];
  // Escape dismisses the hover tools (WCAG 1.4.13, #1111): the name gets its room back until the
  // pointer leaves the line and focus leaves its buttons; then hovering shows them again.
  const [pointerIn, setPointerIn] = useState(false);
  const [focusIn, setFocusIn] = useState(false);
  const [toolsAway, setToolsAway] = useState(false);
  const lineRef = useRef<HTMLDivElement>(null);
  const toolsShown = pointerIn || focusIn;
  useEffect(() => {
    if (!toolsShown) return;
    const dismiss = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setToolsAway(true);
      // A tool that had focus leaves with the others; the row keeps it.
      const line = lineRef.current;
      if (line?.contains(document.activeElement)) {
        line.parentElement?.focus({ preventScroll: true });
      }
    };
    document.addEventListener("keydown", dismiss);
    return () => {
      document.removeEventListener("keydown", dismiss);
    };
  }, [toolsShown]);

  let label: string;
  let display: string;
  let tooltip: string | undefined;
  if (row.kind === "favorites") {
    display = t("overview.favorites");
    label = `${display}, ${tp("overview.groupSize", row.count)}`;
  } else if (row.kind === "group") {
    display = row.name;
    label = `${row.name}, ${tp("overview.groupSize", row.count)}`;
    // A long name ends in an ellipsis in a narrow sidebar; hovering shows it whole (#1162).
    tooltip = row.name;
  } else if (row.kind === "owner") {
    display = row.owner || accountLabel;
    const qualified =
      row.showAccount && row.owner !== "" ? `${display} (${accountLabel})` : display;
    label = `${qualified}, ${tp("overview.groupSize", row.count)}`;
    tooltip = qualified;
  } else {
    display = row.showOwner ? row.repo.fullName : row.repo.name;
    // Under an owner node the owner is already said by the parent; elsewhere name it.
    const underOwner = row.level > 1 && row.groupId === null && !row.favorite;
    const named = underOwner ? row.repo.name : row.repo.fullName;
    const weightLabel =
      weight === "high"
        ? t("weight.rowLabelHigh")
        : weight === "low"
          ? t("weight.rowLabelLow")
          : null;
    const weightTip =
      weight === "high" ? t("weight.tipHigh") : weight === "low" ? t("weight.tipLow") : null;
    const extra = [stateText, weightLabel, row.hidden ? t("overview.hiddenMark") : null].filter(
      (x): x is string => x !== null,
    );
    label = [named, ...extra].join(", ");
    tooltip = [row.repo.fullName, ...extra].join(" · ");
    if (weightTip !== null) tooltip = `${tooltip}\n${weightTip}`;
    // Not known yet, or still the state from earlier (#940): said in the label and on hover.
    const age =
      freshness === "pending"
        ? t("startup.repoPending")
        : freshness === "earlier"
          ? t("startup.repoEarlier")
          : null;
    if (age !== null) {
      label = `${label}, ${age}`;
      tooltip = `${tooltip} · ${age}`;
    }
  }
  if (branch && row.kind !== "repo" && settling) {
    // Before every repo is known, a node's size is not known either: no number in its name.
    label = display;
  }
  if (statusText !== null && status !== null) {
    label = `${label}, ${statusText}`;
    // Name and switch, then what goes on now, then what needs the user with what to do (#870).
    tooltip = [tooltip ?? display, ...status.lines].join("\n");
  }

  return (
    <li
      role="treeitem"
      aria-level={row.level}
      aria-setsize={row.siblings}
      aria-posinset={row.index + 1}
      aria-expanded={branch ? row.expanded : undefined}
      // Groups can be picked too (#337); a repo with issue rows is a branch but still
      // carries the open and multi selection (#1353); other nodes are never selected.
      aria-selected={
        row.kind === "group"
          ? picked
          : row.kind === "repo"
            ? selected
            : branch
              ? undefined
              : selected
      }
      style={{ "--depth": String(row.level - 1) } as CSSProperties}
      // An explicit name for every row: computed from content, a repo row would also read
      // its actions button and its state marker.
      aria-label={label}
      tabIndex={tabStop ? 0 : -1}
      className={`repo-row repo-row--${row.kind}${spaced ? " repo-row--spaced" : ""}`}
      data-row-id={row.id}
      // The agent session shortcut opens the focused repo (#337).
      data-session-account={row.kind === "repo" ? row.repo.account : undefined}
      data-session-repo={row.kind === "repo" ? row.repo.fullName : undefined}
      data-state={state ?? undefined}
      data-selected={selected || (row.kind === "group" && picked) || undefined}
      data-marked-line={markedLine !== null || undefined}
      data-picked={picked || undefined}
      data-drop={dropAt ?? undefined}
      data-dragged={dragged || undefined}
      data-work={lines.length > 0 || undefined}
      data-hidden={(row.kind === "repo" && row.hidden) || undefined}
      data-favorite={(row.kind === "repo" && row.favorite) || undefined}
      data-testid={testId}
      onFocus={(e) => {
        if (e.target === e.currentTarget) onFocus(row.id);
      }}
      onKeyDown={(e) => {
        onKeyDown(e, row);
      }}
      onMouseDown={(e) => {
        // Shift-click picks a range of rows, not a range of text.
        if (e.shiftKey && (row.kind === "repo" || row.kind === "group")) e.preventDefault();
      }}
      onClick={(e) => {
        const target = e.target as HTMLElement;
        // Buttons and the issue lines act on their own.
        if (target.closest("button, [data-line-id]") !== null) return;
        // A repo opens; its chevron (and the node rows) fold. Alt folds the whole level.
        if (row.kind === "repo" && (!branch || target.closest(".repo-row__caret") === null)) {
          // Shift picks a range, ⌘ (macOS) or Ctrl adds one repo; neither opens it (#337).
          const mode = clickMode(e, MAC);
          onPick(row.id, mode);
          if (mode === "plain") onOpenRepo(row.repo.key);
          return;
        }
        // Shift or ⌘/Ctrl on a group picks it like a repo; a plain click folds it as before.
        if (row.kind === "group") {
          const mode = clickMode(e, MAC);
          if (mode !== "plain") {
            onPick(row.id, mode);
            return;
          }
        }
        if (branch) onToggle(row.id, e.altKey);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        if (movable) onMenu(row.id);
      }}
    >
      <div
        className={`repo-row__line${
          // Icon and name carry the switch's state (#909, #920): accent icon while the autopilot is
          // on, grey icon and name otherwise; the switch shows on hover. No mark behind the name:
          // the global halt is said once in the header, here only in the label and tooltip.
          // In direct mode there is no switch (#1048): the row keeps the plain look.
          row.kind === "repo" && state !== null
            ? state === "active"
              ? " repo-row__line--autopilot"
              : " repo-row__line--paused"
            : ""
        }`}
        title={tooltip}
        ref={lineRef}
        data-tools-away={toolsAway || undefined}
        onPointerEnter={() => {
          setPointerIn(true);
        }}
        onPointerLeave={() => {
          setPointerIn(false);
          if (!focusIn) setToolsAway(false);
        }}
        onFocus={() => {
          setFocusIn(true);
        }}
        onBlur={(e) => {
          if (e.currentTarget.contains(e.relatedTarget)) return;
          setFocusIn(false);
          if (!pointerIn) setToolsAway(false);
        }}
      >
        {/* Leaves keep the caret's room so every icon of a level lines up. */}
        <span className="repo-row__caret" aria-hidden="true" data-testid={`${testId}-caret`}>
          {branch && <Icon name={row.expanded ? "down" : "chevron"} />}
        </span>
        <span className="repo-row__icon" aria-hidden="true">
          {/* A worker on it right now turns in front of the name (#867), whatever else goes on. */}
          {status?.working === true ? (
            <StateMark state="working" testId={testId} />
          ) : (
            <Icon name={ROW_ICON[row.kind]} />
          )}
        </span>
        <span className="repo-row__name">
          {row.kind === "repo" ? <RepoName className="repo-row__repo" name={display} /> : display}
        </span>
        {row.kind === "repo" && weight !== "normal" && (
          <span
            className={`repo-row__weight repo-row__weight--${weight}`}
            aria-hidden="true"
            title={t(weight === "high" ? "weight.tipHigh" : "weight.tipLow")}
            data-weight={weight}
            data-testid={`${testId}-weight`}
          >
            <Icon name={weight === "high" ? "arrowUp" : "arrowDown"} />
          </span>
        )}
        {row.kind === "owner" && row.showAccount && row.owner !== "" && (
          <span className="repo-row__account" aria-hidden="true">
            {accountLabel}
          </span>
        )}
        {row.kind !== "repo" && !row.expanded && !settling && (
          <span className="repo-row__count" aria-hidden="true">
            {row.count}
          </span>
        )}
        {freshness === "pending" && (
          // Its data is on the way (#940): a calm placeholder where its state will show.
          <span
            className="repo-row__pending shimmer"
            aria-hidden="true"
            data-testid={`${testId}-pending`}
          />
        )}
        {needs !== null && needsText !== "" && (
          // Only what needs the user gets a mark (#740): a control that opens it, with the count
          // when there are several. What the autopilot handles itself is in the tooltip only.
          // Out of the tab order like the star; the row's menu offers the same.
          <button
            type="button"
            className="repo-row__needs"
            tabIndex={-1}
            aria-label={needsText}
            title={needsText}
            onClick={() => {
              onNeeds(needs);
            }}
            data-testid={`${testId}-needs`}
          >
            <NeedsYouMark />
            {status !== null && status.needs > 1 && (
              <span className="repo-row__needs-count" aria-hidden="true">
                {status.needs}
              </span>
            )}
          </button>
        )}
        {state === "active" && activeNote?.kind === "failed" && (
          // A shape, not only a colour: the failed poll reads as "!" (the label says why, and so
          // does hovering the mark; the row's menu offers the way out).
          <span
            className="repo-row__marker repo-row__marker--failed"
            aria-hidden="true"
            title={stateText ?? undefined}
            data-testid={`${testId}-poll-failed`}
          >
            !
          </span>
        )}
        {state === "active" && activeNote?.kind === "blocked" && (
          // Autopilot on, but no ready issue can start (#2531): a shape, not only a colour; the
          // tooltip and the row's name say it, the repository's page has the fix.
          <span
            className="repo-row__marker repo-row__marker--blocked"
            aria-hidden="true"
            title={`${stateText ?? ""}: ${blockadeReasonText(activeNote.blockade)}`}
            data-testid={`${testId}-blocked`}
          >
            !
          </span>
        )}
        {row.kind === "repo" && work !== null && (
          // The repo's one switch (#901): on is the autopilot, off is paused. Always visible, so
          // the row shows its state; out of the tab order like the star, the row's menu offers
          // the same (#337).
          <button
            type="button"
            role="switch"
            className="repo-row__switch"
            tabIndex={-1}
            aria-checked={state === "active"}
            aria-label={t("overview.workToggle", { name: row.repo.fullName })}
            {...(workLocked
              ? loadLock(t("startDialog.lockedWork"))
              : {
                  title: t(
                    work === "pause" ? "overview.workPauseHint" : "overview.workActivateHint",
                  ),
                })}
            onClick={() => {
              if (!workLocked) onWork(row.repo);
            }}
            data-testid={`${testId}-work`}
          >
            <span className="repo-row__switch-thumb" aria-hidden="true" />
          </button>
        )}
        {row.kind === "repo" && (
          // Out of the tab order like the actions button; F does the same from the keyboard.
          <button
            type="button"
            className="repo-row__star"
            tabIndex={-1}
            aria-pressed={row.starred}
            aria-label={t("overview.favoriteToggle", { name: row.repo.fullName })}
            title={t(row.starred ? "overview.favoriteRemove" : "overview.favoriteAdd")}
            onClick={() => {
              onFavorite(row.repo);
            }}
            data-testid={`${testId}-star`}
          >
            <Icon name="star" />
          </button>
        )}
        {movable && (
          <button
            type="button"
            className="repo-row__more"
            tabIndex={-1}
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            aria-label={t("overview.actionsFor", {
              name: row.kind === "repo" ? row.repo.fullName : display,
            })}
            onClick={() => {
              onMenu(row.id);
            }}
            data-testid={`${testId}-actions`}
          >
            <span aria-hidden="true">…</span>
          </button>
        )}
      </div>
      {lines.length > 0 && (
        <WorkLines
          row={row}
          lines={lines}
          now={now}
          testId={testId}
          tabStopLine={tabStopLine}
          markedLine={markedLine}
          onFocus={onLineFocus}
          onKeyDown={onLineKeyDown}
          onOpen={onLineOpen}
        />
      )}
      {emptyHint &&
        (settling ? (
          // Its repos may still come (#940): a placeholder, never "empty".
          <div className="repo-row__empty" aria-hidden="true" data-testid={`${testId}-settling`}>
            <span className="repo-row__ghost shimmer" />
          </div>
        ) : (
          <p className="repo-row__empty">{t("overview.emptyGroup")}</p>
        ))}
    </li>
  );
});

/** Test id suffix of a mark; "running" stays the name of the working mark (#723). */
const MARK_ID: Readonly<Record<IssueState, string>> = {
  waiting: "waiting",
  stuck: "stuck",
  working: "running",
  blocked: "blocked",
  failing: "failing",
  review: "review",
  claimed: "claimed",
  ready: "ready",
  done: "done",
};

/**
 * The state mark of an issue or a repo (#740), decorative: the row's name carries its text.
 * Shapes differ, not only colours (a common agent-tool vocabulary, in Gitoodo's brand): a turning
 * teal ring (static with reduced motion) for work going on now, a magenta "?" disc for what
 * needs you (a question, or an issue the autopilot gave up on), an ink circle with a bar for blocked, an ink triangle for failing checks, an
 * outlined diamond for review, a ring with a dot for work held elsewhere, a dashed ring for
 * ready and a teal check for just finished.
 */
function StateMark({ state, testId }: { readonly state: IssueState; readonly testId?: string }) {
  const id = testId === undefined ? undefined : `${testId}-${MARK_ID[state]}`;
  if (state === "working") return <WorkingMark testId={id} />;
  return (
    <span className={`repo-status repo-status--${state}`} aria-hidden="true" data-testid={id}>
      {state === "waiting" || state === "stuck" ? (
        // The app's one "needs you" mark (#919), the same as in the header.
        <NeedsYouMark />
      ) : (
        <svg viewBox="0 0 12 12" width="12" height="12" focusable="false">
          {SHAPES[state]}
        </svg>
      )}
    </span>
  );
}

const SHAPES: Readonly<Record<Exclude<IssueState, "working" | "waiting" | "stuck">, ReactNode>> = {
  blocked: (
    <>
      <circle cx="6" cy="6" r="5" className="repo-status__line" />
      <path d="M3.4 6h5.2" className="repo-status__line" />
    </>
  ),
  failing: (
    <>
      <path d="M6 1.2 11 10.6H1Z" className="repo-status__line" />
      <path d="M6 4.6v2.8" className="repo-status__line" />
      <circle cx="6" cy="9" r=".7" className="repo-status__ink" />
    </>
  ),
  review: <path d="M6 1 11 6 6 11 1 6Z" className="repo-status__line" />,
  claimed: (
    <>
      <circle cx="6" cy="6" r="5" className="repo-status__line" />
      <circle cx="6" cy="6" r="1.6" className="repo-status__ink" />
    </>
  ),
  ready: <circle cx="6" cy="6" r="5" className="repo-status__line repo-status__line--dashed" />,
  done: <path d="M2.2 6.4 4.8 9 9.8 3.2" className="repo-status__line" />,
};

/** One line of text per issue for the row's description. */
function lineText(line: WorkLine, now: number): string {
  const parts = [`#${String(line.number)}${line.title === "" ? "" : ` ${line.title}`}`];
  parts.push(t(ISSUE_TEXT[line.state]));
  if (line.reason !== "") parts.push(line.reason);
  const agent = agentName(line.agent);
  if (agent !== "") parts.push(agent);
  if (line.at !== null && (line.state === "working" || line.state === "done")) {
    const age = formatAge(Math.max(0, now - line.at));
    parts.push(t(line.state === "done" ? "overview.workEndedAt" : "overview.workSince", { age }));
  }
  return parts.join(", ");
}

/**
 * The issues of a repo, indented under it: state, issue, title, agent, time (#723, #740). Each is
 * a tree item of its own one level below the repo, and so is "+n more"; a click or Enter
 * opens what it is about.
 */
function WorkLines({
  row,
  lines,
  now,
  testId,
  tabStopLine,
  markedLine,
  onFocus,
  onKeyDown,
  onOpen,
}: {
  readonly row: SidebarRow;
  readonly lines: readonly WorkLine[];
  readonly now: number;
  readonly testId: string;
  readonly tabStopLine: string | null;
  readonly markedLine: string | null;
  readonly onFocus: (id: string) => void;
  readonly onKeyDown: (
    event: KeyboardEvent<HTMLElement>,
    row: SidebarRow,
    number: number | null,
  ) => void;
  readonly onOpen: (row: SidebarRow, number: number | null) => void;
}) {
  const shown = shownLines(lines);
  const more = lines.length - shown.length;
  const size = shown.length + (more > 0 ? 1 : 0);
  const assign = useReleaseAssign();
  /** The issue's release choice (#1439), from the context menu or Shift+F10; `null` without one. */
  const releaseOf = (number: number | null) => {
    if (row.kind !== "repo" || number === null) return null;
    const ref = { account: row.repo.account, repo: row.repo.fullName, number };
    return assign.offer(ref) === "choose" ? ref : null;
  };
  /** The props every line item shares. */
  const item = (number: number | null, index: number) => {
    const id = lineId(row.id, number);
    const release = releaseOf(number);
    return {
      role: "treeitem",
      "aria-level": row.level + 1,
      "aria-setsize": size,
      "aria-posinset": index + 1,
      "aria-selected": markedLine === id,
      tabIndex: tabStopLine === id ? 0 : -1,
      "data-line-id": id,
      "data-selected": markedLine === id || undefined,
      onFocus: (e: { target: EventTarget; currentTarget: EventTarget }) => {
        if (e.target === e.currentTarget) onFocus(id);
      },
      onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
        if (release !== null && e.key === "F10" && e.shiftKey) {
          e.preventDefault();
          e.stopPropagation();
          assign.open(release);
          return;
        }
        onKeyDown(e, row, number);
      },
      onClick: () => {
        onOpen(row, number);
      },
      onContextMenu: (e: ReactMouseEvent<HTMLElement>) => {
        if (release === null) return;
        e.preventDefault();
        e.stopPropagation();
        assign.open(release);
      },
      "aria-keyshortcuts": release === null ? undefined : "Shift+F10",
    } as const;
  };
  return (
    <ul className="repo-work" role="group" data-testid={`${testId}-work`}>
      {shown.map((line, index) => (
        <li
          key={`${line.state}${String(line.number)}`}
          {...item(line.number, index)}
          className="repo-work__line"
          data-state={line.state}
          aria-label={lineText(line, now)}
          title={`${lineText(line, now)}\n${t(STATE_HELP[line.state])}`}
          data-testid={`${testId}-line-${String(line.number)}`}
        >
          <span className="repo-work__mark">
            <StateMark state={line.state} />
          </span>
          <span className="repo-work__title">
            <span className="repo-work__number">#{line.number}</span>
            {line.title !== "" && ` ${line.title}`}
          </span>
          {/* A running worker always shows its agent; one without a known agent the glyph. */}
          {(line.agent !== null || line.state === "working") && (
            <AgentIcon agent={line.agent} decorative />
          )}
          {line.at !== null && (line.state === "working" || line.state === "done") && (
            <span className="repo-work__time">{formatElapsed(Math.max(0, now - line.at))}</span>
          )}
        </li>
      ))}
      {more > 0 && (
        <li
          {...item(null, shown.length)}
          className="repo-work__line repo-work__more"
          aria-label={tp("overview.workMoreOpen", more)}
          title={tp("overview.workMoreOpen", more)}
          data-testid={`${testId}-line-more`}
        >
          {tp("overview.workMore", more)}
        </li>
      )}
    </ul>
  );
}

// ---- Actions menu ----

interface Place {
  /** 0-based. */
  readonly pos: number;
  readonly count: number;
}

interface RowMenuProps {
  /** The app mode (#1048): in direct mode a repo's menu offers no autopilot switch. */
  readonly orchestrator: boolean | null;
  /** The repo states still load (#1692): the switch items say so instead of acting. */
  readonly workLocked: boolean;
  readonly row: SidebarRow;
  readonly name: string;
  /** The row is part of a multi-selection: the menu acts on all `bulkCount` repos. */
  readonly bulk: BulkPlan | null;
  readonly bulkCount: number;
  /** Groups in the pick: they cannot move into themselves or a group inside them. */
  readonly pickedGroups: readonly string[];
  readonly onBulkWork: (action: "pause" | "activate") => void;
  /** Opens the removal dialog for these repo keys. */
  readonly onBulkRemove: (keys: readonly string[]) => void;
  readonly moveOnly: boolean;
  readonly groups: GroupsModel["groups"];
  readonly model: GroupsModel;
  readonly manual: boolean;
  readonly place: Place;
  readonly onClose: (refocus: boolean) => void;
  readonly onRename: (id: string) => void;
  /** "New group inside" on a group. */
  readonly onCreateIn: (id: string) => void;
  readonly onDelete: (row: SidebarRow) => void;
  readonly onStep: (row: SidebarRow, how: MoveStep) => void;
  /** Switch the sort to the free arrangement. */
  readonly onFree: () => void;
  /** Show the "Move to group" targets in place of the menu. */
  readonly onMoveMenu: (row: SidebarRow) => void;
  readonly onMoveTo: (row: SidebarRow, groupId: string | null) => void;
  readonly onFavorite: (row: SidebarRow) => void;
  readonly onHide: (row: SidebarRow) => void;
  readonly onWork: (row: SidebarRow) => void;
  /** Current precedence of the repo or group (`"mixed"` when a group's members disagree). */
  readonly weight: RepoWeight | "mixed" | null;
  /** Number of live repositories currently inside a group (including nested subgroups). */
  readonly groupRepoCount: number;
  readonly onWeight: (row: SidebarRow, level: RepoWeight) => void;
  /** "Settings" of a repository (#926); absent where no settings can open. */
  readonly onSettings: ((row: SidebarRow) => void) | null;
  /** The repo's last poll failed (#337): the menu offers to read it again. */
  readonly pollFailed: boolean;
  readonly onRetry: () => void;
  /** The worker account that cannot reach the repo, so the menu offers to grant access. */
  readonly grantAccess: WorkerAccessProblem | null;
  readonly onGrantAccess: (problem: WorkerAccessProblem, repo: string) => void;
  /** Opens what needs the user, as the row's mark does; `null` when nothing does. */
  readonly needs: { readonly count: number; readonly open: () => void } | null;
}

interface MenuItem {
  readonly id: string;
  readonly label: string;
  readonly hint?: string;
  readonly disabled?: boolean;
  readonly section?: string;
  readonly sectionNote?: string;
  readonly role?: "menuitem" | "menuitemradio";
  readonly checked?: boolean;
  readonly icon?: IconName | undefined;
  readonly run: () => void;
}

/** Move up, move down, to the top, to the bottom: the items for a row at `place`. */
function moveItems(
  row: SidebarRow,
  place: Place,
  onStep: (row: SidebarRow, how: MoveStep) => void,
): MenuItem[] {
  const first = place.pos <= 0;
  const last = place.pos >= place.count - 1;
  const item = (id: string, label: MessageKey, how: MoveStep, disabled: boolean): MenuItem => ({
    id,
    label: t(label),
    disabled,
    run: () => {
      onStep(row, how);
    },
  });
  return [
    item("up", "overview.moveUp", -1, first),
    item("down", "overview.moveDown", 1, last),
    item("top", "overview.moveTop", "first", first),
    item("bottom", "overview.moveBottom", "last", last),
  ];
}

function RowMenu({
  row,
  orchestrator,
  workLocked,
  name,
  bulk,
  bulkCount,
  pickedGroups,
  onBulkWork,
  onBulkRemove,
  moveOnly,
  groups,
  model,
  manual,
  place,
  onClose,
  onRename,
  onCreateIn,
  onDelete,
  onStep,
  onFree,
  onMoveMenu,
  onMoveTo,
  onFavorite,
  onHide,
  onWork,
  weight,
  groupRepoCount,
  onWeight,
  onSettings,
  pollFailed,
  onRetry,
  grantAccess,
  onGrantAccess,
  needs,
}: RowMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{
    top: number;
    inlineEnd: number;
    maxHeight: number | undefined;
  } | null>(null);

  const items: MenuItem[] = [];
  // The keyboard's way to the row's "needs you" mark, which stays out of the tab order.
  if (needs !== null && bulk === null && !moveOnly) {
    items.push({
      id: "needs",
      label: t("overview.needsOpen"),
      hint: tp("overview.needsMark", needs.count),
      run: needs.open,
    });
  }
  if (bulk !== null && !moveOnly) {
    if (bulk.pause.length > 0)
      items.push({
        id: "work-pause",
        label: tp("overview.bulkPause", bulk.pause.length),
        hint: workLocked ? t("startDialog.lockedWork") : t("overview.workPauseHint"),
        disabled: workLocked,
        run: () => {
          onBulkWork("pause");
        },
      });
    if (bulk.activate.length > 0)
      items.push({
        id: "work-activate",
        label: tp("overview.bulkActivate", bulk.activate.length),
        hint: workLocked ? t("startDialog.lockedWork") : t("overview.workActivateHint"),
        disabled: workLocked,
        run: () => {
          onBulkWork("activate");
        },
      });
    const star = bulk.star.length > 0;
    if (bulk.star.length + bulk.unstar.length > 0)
      items.push({
        id: "favorite",
        label: tp(
          star ? "overview.bulkFavorite" : "overview.bulkUnfavorite",
          star ? bulk.star.length : bulk.unstar.length,
        ),
        run: () => {
          onFavorite(row);
        },
      });
    if (bulk.remove.length > 0)
      items.push({
        id: "remove",
        label: tp("repoRemove.menuMany", bulk.remove.length),
        run: () => {
          onBulkRemove(bulk.remove);
        },
      });
    items.push({
      id: "to-group",
      label: tp(pickedGroups.length > 0 ? "overview.itemsMove" : "overview.bulkMove", bulkCount),
      disabled: groups.length === 0,
      run: () => {
        onMoveMenu(row);
      },
    });
  } else if (row.kind === "group" && !moveOnly) {
    const id = row.groupId;
    if (orchestrator !== false) {
      const section = weight === "mixed" ? t("weight.menuSectionMixed") : t("weight.title");
      const sectionNote =
        groupRepoCount === 0
          ? t("weight.menuGroupEmpty")
          : tp("weight.menuGroupHint", groupRepoCount);
      for (const level of WEIGHT_LEVELS) {
        items.push({
          id: `weight-${level}`,
          label: t(WEIGHT_TEXT[level]),
          section,
          sectionNote,
          role: "menuitemradio",
          checked: weight === level,
          icon: WEIGHT_ICON[level],
          disabled: groupRepoCount === 0,
          run: () => {
            onWeight(row, level);
          },
        });
      }
    }
    items.push({
      id: "rename",
      label: t("overview.rename"),
      run: () => {
        onRename(id);
      },
    });
    items.push({
      id: "new-inside",
      label: t("overview.newSubgroup"),
      run: () => {
        onCreateIn(id);
      },
    });
    if (manual) items.push(...moveItems(row, place, onStep));
    else
      items.push({
        id: "free",
        label: t("overview.freeArrange"),
        hint: t("overview.sortAutoHint"),
        run: onFree,
      });
    items.push({
      id: "to-group",
      label: t("overview.moveToGroup"),
      // Somewhere to go: another group it may enter, or the top level from inside a group.
      disabled:
        row.parentId === null &&
        !groups.some((g) => g.id !== row.parentId && canNest(model, id, g.id)),
      run: () => {
        onMoveMenu(row);
      },
    });
    items.push({
      id: "delete",
      label: t("overview.deleteGroup"),
      hint: t("overview.deleteHint"),
      run: () => {
        onDelete(row);
      },
    });
  } else if (row.kind === "repo" && !moveOnly) {
    const work = workAction(shownRepoState(row.repo.state, orchestrator));
    if (work !== null) {
      items.push({
        id: "work",
        label: t(work === "pause" ? "overview.workPause" : "overview.workActivate"),
        hint: workLocked
          ? t("startDialog.lockedWork")
          : t(work === "pause" ? "overview.workPauseHint" : "overview.workActivateHint"),
        disabled: workLocked,
        run: () => {
          onWork(row);
        },
      });
    }
    if (orchestrator !== false) {
      const section = t("weight.title");
      for (const level of WEIGHT_LEVELS) {
        items.push({
          id: `weight-${level}`,
          label: t(WEIGHT_TEXT[level]),
          section,
          role: "menuitemradio",
          checked: weight === level,
          icon: WEIGHT_ICON[level],
          run: () => {
            onWeight(row, level);
          },
        });
      }
    }
    items.push({
      id: "inquiry",
      label: t("inquiry.menu"),
      run: () => {
        // The menu goes first and the row takes the focus back, as for "Remove" (#1158).
        onClose(true);
        const key = row.repo.key;
        requestAnimationFrame(() => {
          openInquiry(key);
        });
      },
    });
    if (onSettings !== null)
      items.push({
        id: "settings",
        label: t("repoSettings.menu"),
        run: () => {
          onSettings(row);
        },
      });
    if (grantAccess !== null)
      items.push({
        id: "grant-access",
        label: t("overview.accessGrant"),
        hint: t("overview.accessGrantHint"),
        run: () => {
          onGrantAccess(grantAccess, row.repo.fullName);
        },
      });
    else if (pollFailed)
      items.push({
        id: "retry",
        label: t("overview.pollRetry"),
        hint: t("overview.pollRetryHint"),
        run: onRetry,
      });
    items.push({
      id: "favorite",
      label: t(row.starred ? "overview.favoriteRemove" : "overview.favoriteAdd"),
      run: () => {
        onFavorite(row);
      },
    });
    if (manual) items.push(...moveItems(row, place, onStep));
    else
      items.push({
        id: "free",
        label: t("overview.freeArrange"),
        hint: t("overview.sortAutoHint"),
        run: onFree,
      });
    items.push({
      id: "to-group",
      label: t("overview.moveToGroup"),
      // Without any group there is nowhere to go from outside one.
      disabled: groups.length === 0 && row.groupId === null,
      run: () => {
        onMoveMenu(row);
      },
    });
    items.push({
      id: "hide",
      label: t(row.hidden ? "overview.showRepo" : "overview.hideRepo"),
      run: () => {
        onHide(row);
      },
    });
    items.push({
      id: "remove",
      label: t("repoRemove.menu"),
      run: () => {
        // The row takes the focus back first: the dialog returns it there when cancelled, not to
        // this item, which leaves with the menu (#1158).
        onClose(true);
        const target = { account: row.repo.account, repo: row.repo.fullName, forge: row.repo.kind };
        requestAnimationFrame(() => {
          openRepoRemove([target]);
        });
      },
    });
  } else if (row.kind === "repo" || row.kind === "group") {
    // Nested groups read as their path ("Clients › Web"); a group never goes into itself or a
    // group inside it (#337), nor into the group it already sits in.
    const moving = bulk !== null ? pickedGroups : row.kind === "group" ? [row.groupId] : [];
    const here = bulk !== null ? undefined : row.kind === "group" ? row.parentId : row.groupId;
    for (const g of groups) {
      if (moving.some((id) => !canNest(model, id, g.id))) continue;
      items.push({
        id: `to-${g.id}`,
        label: groupPath(model, g.id).join(" › "),
        section: t("overview.moveTo"),
        disabled: g.id === here,
        run: () => {
          onMoveTo(row, g.id);
        },
      });
    }
    const groupsOnly =
      row.kind === "group" && (bulk === null || bulk.star.length + bulk.unstar.length === 0);
    items.push({
      id: "to-ungrouped",
      label: t(groupsOnly ? "overview.topLevel" : "overview.ungrouped"),
      section: t("overview.moveTo"),
      disabled: here === null,
      run: () => {
        onMoveTo(row, null);
      },
    });
  }
  // Place the menu under its row, aligned to the row's end side.
  useLayoutEffect(() => {
    const anchor = document.querySelector(`[data-row-id="${CSS.escape(row.id)}"]`);
    const menu = ref.current;
    const host = menu?.offsetParent;
    if (!anchor || !host) return;
    const box = anchor.getBoundingClientRect();
    const frame = host.getBoundingClientRect();
    const rtl = document.documentElement.dir === "rtl";
    // Not enough room below the row in the visible list: open upwards, not above the list's
    // top while the menu fits below it, else up to the top of the scrolling view (#1162). The
    // visible list ends at its scrolling view, above the status bar, not at the window's edge;
    // a menu taller than that view gets its height capped and scrolls inside.
    const view = visibleArea(menu);
    const visibleBottom = Math.min(frame.bottom, view.bottom);
    const natural = menu.offsetHeight;
    const visibleTop = menuTopLimit(
      Math.max(frame.top, view.top),
      view.top,
      visibleBottom,
      natural,
      MENU_GAP,
    );
    const room = menuRoom(visibleTop, visibleBottom, MENU_GAP);
    const height = Math.min(natural, room);
    const below = box.bottom + height <= visibleBottom;
    const top = below
      ? box.bottom
      : Math.max(Math.min(box.top - height, visibleBottom - height), visibleTop);
    setPos({
      top: top - frame.top + host.scrollTop,
      inlineEnd: rtl ? box.left - frame.left : frame.right - box.right,
      maxHeight: natural > room ? room : undefined,
    });
  }, [row.id]);

  // Focus the first item once, when the menu opens. Without scrolling: this runs before the
  // placement above is applied, while the menu still sits at the top of the sidebar; in a
  // scrolled repository list (400 x 320) focusing it there scrolled the list back to its start
  // and moved the placed menu under the status bar (#1162). The placement keeps it in view.
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>(MENU_ITEM_SELECTOR)?.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    const away = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) onClose(false);
    };
    document.addEventListener("pointerdown", away);
    return () => {
      document.removeEventListener("pointerdown", away);
    };
  }, [onClose]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const list = [...(ref.current?.querySelectorAll<HTMLElement>(MENU_ITEM_SELECTOR) ?? [])];
    const at = list.indexOf(document.activeElement as HTMLElement);
    const key = STEP_KEYS[event.key];
    if (key !== undefined) {
      event.preventDefault();
      list[listStep(key, at, list.length) ?? 0]?.focus();
    } else if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      onClose(true);
    }
  };

  let lastSection: string | undefined;
  return (
    <div
      ref={ref}
      className="repo-menu"
      role="menu"
      aria-label={
        bulk === null
          ? t("overview.actionsFor", { name })
          : tp(
              pickedGroups.length > 0 ? "overview.itemsActions" : "overview.bulkActions",
              bulkCount,
            )
      }
      // No hidden first frame: a hidden menu cannot take focus. The layout effect places it
      // before the first paint.
      style={{ top: pos?.top ?? 0, insetInlineEnd: pos?.inlineEnd ?? 0, maxHeight: pos?.maxHeight }}
      onKeyDown={onKeyDown}
      data-testid="sidebar-menu"
    >
      {items.map((item, index) => {
        const sectionChanged = item.section !== lastSection;
        const header = sectionChanged ? item.section : undefined;
        const divided = index > 0 && sectionChanged;
        lastSection = item.section;
        const role = item.role ?? "menuitem";
        return (
          <div key={item.id} role="none" className={divided ? "repo-menu__group" : undefined}>
            {header !== undefined && (
              <p
                className="repo-menu__section"
                role="presentation"
                data-testid="sidebar-menu-section"
              >
                {header}
              </p>
            )}
            {header !== undefined && item.sectionNote !== undefined && (
              <p className="repo-menu__section-note" role="presentation">
                {item.sectionNote}
              </p>
            )}
            <button
              type="button"
              role={role}
              tabIndex={-1}
              className="repo-menu__item"
              aria-checked={role === "menuitemradio" ? item.checked === true : undefined}
              aria-disabled={item.disabled === true ? true : undefined}
              aria-describedby={item.hint ? `repo-menu-${item.id}` : undefined}
              onClick={() => {
                if (!item.disabled) item.run();
              }}
              data-testid={`sidebar-menu-${item.id}`}
            >
              <span className="repo-menu__row">
                {(item.icon !== undefined || role === "menuitemradio") && (
                  <span className="repo-menu__icon" aria-hidden="true">
                    {item.icon !== undefined && <Icon name={item.icon} />}
                  </span>
                )}
                <span className="repo-menu__label">{item.label}</span>
                {role === "menuitemradio" && item.checked === true && (
                  <span className="repo-menu__check" aria-hidden="true">
                    <Icon name="check" />
                  </span>
                )}
              </span>
              {item.hint && (
                <span className="repo-menu__hint" id={`repo-menu-${item.id}`}>
                  {item.hint}
                </span>
              )}
            </button>
          </div>
        );
      })}
    </div>
  );
}

// ---- Small parts ----

/** "3 selected" and what can be done to all of them at once (#337). */
function PickBar({
  count,
  plan,
  groups,
  canMove,
  workLocked,
  onWork,
  onFavorite,
  onMove,
  onClear,
}: {
  readonly count: number;
  readonly plan: BulkPlan;
  /** Groups are picked too: the labels say "items" instead of "repos". */
  readonly groups: boolean;
  readonly canMove: boolean;
  /** The repo states still load (#1692). */
  readonly workLocked: boolean;
  readonly onWork: (action: "pause" | "activate") => void;
  readonly onFavorite: () => void;
  readonly onMove: () => void;
  readonly onClear: () => void;
}) {
  const star = plan.star.length > 0;
  return (
    <div
      className="repo-pickbar"
      role="group"
      aria-label={tp(groups ? "overview.itemsActions" : "overview.bulkActions", count)}
      data-testid="sidebar-pickbar"
    >
      <span className="repo-pickbar__count" data-testid="sidebar-pickbar-count">
        {tp("overview.picked", count)}
      </span>
      <div className="repo-pickbar__actions">
        {plan.pause.length > 0 && (
          <PickButton
            icon="pause"
            label={tp("overview.bulkPause", plan.pause.length)}
            hint={t("overview.workPauseHint")}
            locked={workLocked ? t("startDialog.lockedWork") : null}
            onClick={() => {
              onWork("pause");
            }}
            testId="sidebar-pickbar-pause"
          />
        )}
        {plan.activate.length > 0 && (
          <PickButton
            icon="play"
            label={tp("overview.bulkActivate", plan.activate.length)}
            hint={t("overview.workActivateHint")}
            locked={workLocked ? t("startDialog.lockedWork") : null}
            onClick={() => {
              onWork("activate");
            }}
            testId="sidebar-pickbar-activate"
          />
        )}
        {/* Only repos become favourites; a pick of groups alone has nothing to star. */}
        {plan.star.length + plan.unstar.length > 0 && (
          <PickButton
            icon="star"
            label={tp(
              star ? "overview.bulkFavorite" : "overview.bulkUnfavorite",
              star ? plan.star.length : plan.unstar.length,
            )}
            pressed={!star}
            onClick={onFavorite}
            testId="sidebar-pickbar-favorite"
          />
        )}
        {canMove && (
          <PickButton
            icon="folder"
            label={tp(groups ? "overview.itemsMove" : "overview.bulkMove", count)}
            menu
            onClick={onMove}
            testId="sidebar-pickbar-move"
          />
        )}
      </div>
      <PickButton
        icon="close"
        label={t("overview.pickClear")}
        onClick={onClear}
        testId="sidebar-pickbar-clear"
      />
    </div>
  );
}

/** An icon button of the pick bar; its full text is its name and tooltip (the menu says it too). */
function PickButton({
  icon,
  label,
  hint,
  pressed,
  menu,
  locked = null,
  onClick,
  testId,
}: {
  readonly icon: IconName;
  readonly label: string;
  readonly hint?: string;
  readonly pressed?: boolean;
  readonly menu?: boolean;
  /** Why the action waits (#1692); it then reads as unavailable and ignores clicks. */
  readonly locked?: string | null;
  readonly onClick: () => void;
  readonly testId: string;
}) {
  return (
    <button
      type="button"
      className="repo-sidebar__icon-button repo-pickbar__button"
      aria-label={label}
      aria-pressed={pressed}
      aria-haspopup={menu === true ? "menu" : undefined}
      title={hint === undefined ? label : `${label}: ${hint}`}
      {...(locked === null ? {} : loadLock(locked, label))}
      onClick={locked === null ? onClick : undefined}
      data-testid={testId}
    >
      <Icon name={icon} />
    </button>
  );
}

function NameForm({
  testId,
  submitText,
  initial,
  onSubmit,
  onCancel,
}: {
  readonly testId: string;
  readonly submitText: string;
  readonly initial: string;
  readonly onSubmit: (name: string) => void;
  readonly onCancel: () => void;
}) {
  const [name, setName] = useState(initial);
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    // The control that opened the form ("New group") takes the focus back when it closes with
    // Escape or Cancel; WebKit dropped it to the page (#1163). A submit that focuses the new
    // group, or an opener that has gone with a menu, leaves it be.
    const opener = currentOpener();
    inputRef.current?.focus();
    inputRef.current?.select();
    return () => {
      requestAnimationFrame(() => {
        if (opener?.isConnected === true && focusLost(document.activeElement, document.body)) {
          opener.focus();
        }
      });
    };
  }, []);
  return (
    <form
      className="repo-sidebar__form"
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit(name);
      }}
      data-testid={testId}
    >
      <Input
        ref={inputRef}
        aria-label={t("overview.groupName")}
        placeholder={t("overview.groupName")}
        value={name}
        onChange={(e) => {
          setName(e.currentTarget.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            onCancel();
          }
        }}
        data-testid={`${testId}-name`}
      />
      <div className="repo-sidebar__form-actions">
        <Button variant="secondary" onClick={onCancel} data-testid={`${testId}-cancel`}>
          {t("overview.cancel")}
        </Button>
        <Button
          variant="secondary"
          type="submit"
          disabled={name.trim() === ""}
          data-testid={`${testId}-submit`}
        >
          {submitText}
        </Button>
      </div>
    </form>
  );
}

function FilterGroup({
  legend,
  testId,
  values,
  chosen,
  label,
  onToggle,
}: {
  readonly legend: string;
  readonly testId: string;
  readonly values: readonly string[];
  readonly chosen: readonly string[];
  readonly label: (value: string) => string;
  readonly onToggle: (value: string) => void;
}) {
  if (!listFilterShown(values, chosen)) return null;
  return (
    <fieldset className="repo-filter" data-testid={`sidebar-filter-${testId}`}>
      <legend className="repo-filter__legend">{legend}</legend>
      <div className="repo-filter__chips">
        {values.map((value) => (
          <button
            key={value}
            type="button"
            className="repo-filter__chip"
            aria-pressed={chosen.includes(value)}
            onClick={() => {
              onToggle(value);
            }}
            data-testid={`sidebar-filter-${testId}-${value}`}
          >
            {label(value)}
          </button>
        ))}
      </div>
    </fieldset>
  );
}
