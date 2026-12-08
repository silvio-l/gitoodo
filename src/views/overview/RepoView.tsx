// Repo page (#492, #879, #2410): one repository opened from the sidebar, the repo list or the
// overview. Its running sessions take the full width on top, followed by its issues and pull
// requests in work order (first 15 shown, expandable or linked to "All repositories" → Issues).
// The data is the live sync data the overview reads too, narrowed to this one repo.

import { rowsLoadingFor } from "../../state/loading";
import { LoadLine } from "../shell/LoadLine";
import { RepoInstructionDialog } from "./RepoInstructionDialog";
import { FileBrowser } from "../files/FileBrowser";
import { AutopilotSwitch } from "./AutopilotSwitch";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { t, tp, useLanguage } from "../../i18n";
import type { ItemRef, RepoFocus, RepoShown } from "../../state/router";
import { useNow, useSync } from "../../state/sync";
import { EmptyState } from "../../ui/EmptyState";
import { useSessionContext } from "../agentSession/sessionStore";
import { focusLost } from "../../ui/focusRescue";
import { Icon } from "../../ui/Icon";
import type { RepoWorkspace } from "../sidebar/useRepoWorkspace";
import { SearchField } from "../../ui/SearchField";
import { RepoItemList } from "./RepoItemList";
import { RepoItemSheet } from "./RepoItemSheet";
import { RepoSessions } from "./RepoSessions";
import { FocusHeldCard } from "./FocusHeldCard";
import { Attention } from "../status/Attention";
import { BlockadeNotice } from "./BlockadeNotice";
import { BranchNotice } from "./BranchNotice";
import { repoBlockade } from "../../state/repoBlockade";
import { SessionSteering } from "../dashboard/SessionSteering";
import { NewTaskDialog } from "./NewTaskDialog";
import { PausedIdeaHint } from "./PausedIdeaHint";
import type { TaskMode } from "./bugReport";
import { plannedReleases } from "../dashboard/releaseEdit";
import { focusHeld, focusWait, focusWaitText } from "../dashboard/releaseFocus";
import { Button } from "../../ui/Button";
import { MenuButton, type MenuEntry } from "../dashboard/ReleaseMenu";
import { openInquiry } from "./inquiryOpener";
import { retryRepoPoll } from "../../state/repoWork";
import {
  labelsWithPending,
  priorityKey,
  usePendingPriorities,
  usePriorityNames,
  withPendingPriorities,
} from "../../state/priority";
import { itemLinks, itemStub } from "./itemThread";
import { useClosedItems, type ClosedItems } from "./useClosedItems";
import { itemStanding, standingText, withCreated, type NewTask } from "./itemStanding";
import {
  BUCKETS,
  EMPTY_ITEM_FILTER,
  countBuckets,
  filterItems,
  includesDone,
  isItemFiltering,
  lostItem,
  poolTotal,
  queryWords,
  repoItems,
  sortItems,
  type Bucket,
  type BucketCounts,
  type ItemFilter,
  type RepoItem,
  type SortKey,
} from "./repoItems";
import "./OverviewView.css";
import "./RepoView.css";

export interface RepoViewProps {
  readonly workspace: RepoWorkspace;
  readonly repoKey: string | null;
  /** Label of the Back button; `null` where the sidebar is the way back. */
  readonly backLabel: string | null;
  readonly onBack: () => void;
  readonly onOpenQuestion: (item: ItemRef) => void;
  /**
   * Changes each time the repo is opened from the navigation (#947): opened again while shown, the
   * page returns to its start (no session large, no item sheet, scrolled to the top).
   */
  readonly resetRequest?: number;
  /**
   * What to bring up as soon as the page has it ([`RepoFocus`]): an issue or pull request in its
   * sheet (a click on a notification, #939), a worker's session large or the list in view (a line
   * in the sidebar tree). `onFocusTaken` reports that it was handled, also when the page
   * does not have it.
   */
  readonly focus?: RepoFocus | null;
  readonly onFocusTaken?: () => void;
  /** Told what the page shows on top of its start, for the sidebar's marked line. */
  readonly onShown?: (shown: RepoShown | null) => void;
  /** Opens this repository's own settings (#926), at `section` when given. */
  readonly onOpenSettings?: (account: string, repo: string, section?: string) => void;
  /** Opens "All repositories" → Issues pre-filtered to this repository (#2410). */
  readonly onOpenIssues?: (account: string, fullName: string) => void;
}

/** The repository whose settings its page opened: back on the page, their button takes the focus. */
let settingsOpenedFor: string | null = null;

/** Search waits this long after the last keystroke before the list narrows. */
const SEARCH_DEBOUNCE_MS = 150;

function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setSettled(value);
    }, ms);
    return () => {
      window.clearTimeout(timer);
    };
  }, [value, ms]);
  return settled;
}

/** One chip text per bucket: the summary line's wording. */
function bucketText(bucket: Exclude<Bucket, "closed">, count: number): string {
  switch (bucket) {
    case "inProgress":
      return t("overview.sumInProgress", { count });
    case "review":
      return t("overview.sumReview", { count });
    case "blocked":
      return tp("overview.sumBlocked", count);
    case "open":
      return tp("overview.sumOpen", count);
    case "leftBehind":
      return tp("repoItems.leftBehind", count);
    case "pulls":
      return tp("overview.sumPulls", count);
  }
}

/** The "done" chip's text: the forge's count, at least those loaded, or no count at all. */
function doneText(done: ClosedItems): string {
  if (done.items.length === 0 && !done.exact) return t("repoItems.chipDoneBare");
  if (!done.exact && done.more) return t("repoItems.chipDoneAtLeast", { count: done.total });
  return tp("repoItems.chipDone", done.total);
}

/**
 * The summary line as toggle chips (#492): one per bucket with items (and any switched on),
 * several combine with OR, the search narrows further. The "done" chip comes last, once the
 * first page of done items tells there are any (or failed to load: the chip shows the error).
 */
function SummaryChips({
  counts,
  done,
  active,
  onToggle,
}: {
  readonly counts: BucketCounts;
  readonly done: ClosedItems;
  readonly active: readonly Bucket[];
  readonly onToggle: (bucket: Bucket) => void;
}) {
  const shown = BUCKETS.filter((b) => counts[b] > 0 || active.includes(b));
  const doneChip = done.total > 0 || done.error !== null || active.includes("closed");
  if (shown.length === 0 && !doneChip) {
    return (
      <p className="repo-view__summary" data-testid="repo-summary">
        {t("overview.sumNothing")}
      </p>
    );
  }
  return (
    <div
      className="repo-view__chips"
      role="group"
      aria-label={t("repoItems.chipsLabel")}
      data-testid="repo-summary"
    >
      {shown.map((bucket) => (
        <button
          key={bucket}
          type="button"
          className={`repo-view__chip repo-view__chip--${bucket}`}
          aria-pressed={active.includes(bucket)}
          title={bucket === "leftBehind" ? t("repoItems.leftBehindHint") : undefined}
          onClick={() => {
            onToggle(bucket);
          }}
          data-testid={`repo-chip-${bucket}`}
        >
          {bucketText(bucket, counts[bucket])}
        </button>
      ))}
      {doneChip && (
        <button
          type="button"
          className="repo-view__chip repo-view__chip--closed"
          aria-pressed={active.includes("closed")}
          onClick={() => {
            onToggle("closed");
          }}
          data-testid="repo-chip-closed"
        >
          <Icon name="check" />
          {doneText(done)}
        </button>
      )}
    </div>
  );
}

export function RepoView({
  workspace,
  repoKey,
  backLabel,
  onBack,
  onOpenQuestion,
  resetRequest = 0,
  focus = null,
  onFocusTaken,
  onShown,
  onOpenSettings,
  onOpenIssues,
}: RepoViewProps) {
  useLanguage();
  const { snapshots, requestSync, accounts } = useSync();
  const now = useNow();
  const uid = useId();
  // The full list, not the filtered one: a repo opened before a filter change stays open.
  const info = workspace.repos.find((r) => r.key === repoKey);
  // The autopilot is on but no ready issue can start (#2531).
  const blockade = (() => {
    if (info?.state !== "active") return null;
    const issues = workspace.readModel.find(
      (r) => r.account_id === info.account && r.full_name === info.fullName,
    )?.issues;
    return issues === undefined ? null : repoBlockade(issues);
  })();
  // The agent session shortcut opens this repo wherever the focus is on the page (#337).
  useSessionContext(info === undefined ? null : { account: info.account, repo: info.fullName });

  // Search and chips (#492): for this visit of the repo only; a new repo starts unfiltered.
  // A new task becomes a ready issue the autopilot takes (#882). It opens in its sheet at once,
  // saying where it stands, and leads the list until the sync has read it.
  // The form the dialog opens on (#1852): "New task" or "Report a bug"; `null` while closed.
  const [newTask, setNewTask] = useState<TaskMode | null>(null);
  // The dialog opens straight into a paused idea interview (#2062).
  const [toInterview, setToInterview] = useState(false);
  const [created, setCreated] = useState<NewTask | null>(null);
  const [instructionRepo, setInstructionRepo] = useState<string | null>(null);
  // The repository whose files show (#2057); opening another repo closes them.
  const [filesRepo, setFilesRepo] = useState<string | null>(null);
  // An enlarged session is the whole view (#944): one scroll area, the terminal's.
  const [sessionOpen, setSessionOpen] = useState(false);
  // The worker's session opened large (its issue key), and the one asked for by a sidebar line.
  const [zoomKey, setZoomKey] = useState<string | null>(null);
  const [sessionWanted, setSessionWanted] = useState<string | null>(null);
  // Counts the requests to bring the list into view ("+n more" in the sidebar).
  const [listWanted, setListWanted] = useState(0);
  const [filter, setFilter] = useState<ItemFilter>(EMPTY_ITEM_FILTER);
  const [sort, setSort] = useState<SortKey>("queue");
  const [filterRepo, setFilterRepo] = useState(repoKey);
  const [sheet, setSheet] = useState<RepoItem | null>(null);
  const page = useRef<HTMLElement>(null);
  // Opened from the repository list (compact, medium), the pressed row leaves with that list and
  // the focus would fall to the page (#1158): the page's heading takes it, so a screen reader
  // starts at the repository's name, Tab goes on to its actions and Shift+Tab back (#1108). The
  // sidebar beside the page (expanded, wide) keeps its row, so nothing moves there.
  // Back from the repository's settings, their button takes it again, at every size.
  const title = useRef<HTMLHeadingElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const fromSettings = settingsOpenedFor === repoKey;
    settingsOpenedFor = null;
    if (!focusLost(document.activeElement, document.body)) return;
    (fromSettings ? settingsButton.current : null)?.focus();
    if (focusLost(document.activeElement, document.body)) {
      title.current?.focus({ preventScroll: true });
    }
  }, [repoKey]);
  // Resized to a sidebar size, the focused back button leaves: the next control takes the focus,
  // where Tab would go on. A blur without a target (another app) keeps the mark.
  const backFocused = useRef(false);
  const backShown = backLabel !== null;
  useEffect(() => {
    if (backShown || !backFocused.current) return;
    backFocused.current = false;
    if (focusLost(document.activeElement, document.body)) settingsButton.current?.focus();
  }, [backShown]);
  const [resetSeen, setResetSeen] = useState(resetRequest);
  if (resetSeen !== resetRequest) {
    setResetSeen(resetRequest);
    setSheet(null);
    setInstructionRepo(null);
  }
  const shownReset = useRef(resetRequest);
  useEffect(() => {
    if (shownReset.current === resetSeen) return;
    shownReset.current = resetSeen;
    page.current?.scrollIntoView({ block: "start" });
  }, [resetSeen]);
  if (filterRepo !== repoKey) {
    setFilterRepo(repoKey);
    setFilter(EMPTY_ITEM_FILTER);
    setSheet(null);
    setInstructionRepo(null);
  }
  // Done items: the first page with the visit (the chip's count, the search), more on request.
  const closed = useClosedItems(info?.account ?? "", info?.fullName ?? "", info !== undefined);
  const query = useDebounced(filter.query, SEARCH_DEBOUNCE_MS);
  const words = useMemo(() => queryWords(query), [query]);
  const settled = useMemo(() => ({ ...filter, query }), [filter, query]);
  const filtering = isItemFiltering(settled);

  const running = useMemo(() => new Set(workspace.workers.seen.keys()), [workspace.workers]);
  const priorityNames = usePriorityNames();
  const prioritySteps = usePendingPriorities();
  const effectiveReadModel = useMemo(
    () => withPendingPriorities(workspace.readModel, prioritySteps, priorityNames, now),
    [workspace.readModel, prioritySteps, priorityNames, now],
  );
  const items = useMemo(
    () =>
      info === undefined
        ? []
        : withCreated(
            repoItems({
              snapshots,
              account: info.account,
              repo: info.fullName,
              readModel: effectiveReadModel,
              running,
              now,
            }),
            created,
            { account: info.account, repo: info.fullName },
          ).map((item) => {
            // A priority step shows at once, before the forge's snapshot carries it.
            if (item.kind !== "issue" || prioritySteps.size === 0) return item;
            const key = priorityKey(item.account, item.repo, item.number);
            const labels = labelsWithPending(key, item.labels, prioritySteps, priorityNames, now);
            return labels === item.labels ? item : { ...item, labels };
          }),
    [info, snapshots, effectiveReadModel, running, now, created, prioritySteps, priorityNames],
  );
  // An item reopened since its page loaded is open work again, not done.
  const closedRows = useMemo(() => {
    const open = new Set(items.map((i) => i.id));
    return closed.items.filter((i) => !open.has(i.id));
  }, [closed.items, items]);
  // An item that leaves the open list was most likely just closed: the first page of done items
  // is read again so it shows up there.
  const { refresh: refreshClosed } = closed;
  const lastItems = useRef(items);
  useEffect(() => {
    const before = lastItems.current;
    lastItems.current = items;
    if (before !== items && lostItem(before, items)) refreshClosed();
  }, [items, refreshClosed]);
  // Only where the orchestrator takes issues does their priority order them.
  const orchestrated =
    info !== undefined &&
    workspace.readModel.some(
      (m) =>
        m.account_id === info.account &&
        m.full_name === info.fullName &&
        m.state !== "observed" &&
        m.state !== "off",
    );
  const repoPriority = orchestrated ? priorityNames : null;
  // A notification or a sidebar line about one item opens it here (#939): the issue first, else
  // the pull request. Without it in the list (not loaded yet, closed, or known only to the
  // sidebar) the issue's sheet opens by number and reads it from the forge.
  const openItem = (number: number) => {
    if (info === undefined) return;
    setSheet(
      items.find((i) => i.id === `i:${String(number)}`) ??
        items.find((i) => i.id === `p:${String(number)}`) ??
        closedRows.find((i) => i.id === `i:${String(number)}`) ??
        itemStub(info.account, info.fullName, number),
    );
  };
  // A line in the sidebar tree: a working issue's session opens large, as Enter on its
  // tile does; "+n more" brings the list into view. "New task in …" of the jump palette opens
  // the dialog (#1570).
  const [focusDone, setFocusDone] = useState<RepoFocus | null>(null);
  if (focus === null && focusDone !== null) setFocusDone(null);
  if (focus !== null && focusDone !== focus && workspace.loaded && info !== undefined) {
    setFocusDone(focus);
    if (focus.kind === "item") openItem(focus.number);
    else if (focus.kind === "session") setSessionWanted(`${info.key}#${String(focus.number)}`);
    else if (focus.kind === "newTask") setNewTask("task");
    else setListWanted((n) => n + 1);
  }
  useEffect(() => {
    if (focus !== null && focusDone === focus) onFocusTaken?.();
  }, [focus, focusDone, onFocusTaken]);
  // The session's tile opened large, or, with no worker on the issue any more, its sheet.
  const sessionOpened = (found: boolean) => {
    const wanted = sessionWanted;
    setSessionWanted(null);
    if (!found && wanted !== null) openItem(Number(wanted.slice(wanted.lastIndexOf("#") + 1)));
  };
  const shownList = useRef(listWanted);
  useEffect(() => {
    if (shownList.current === listWanted) return;
    shownList.current = listWanted;
    page.current
      ?.querySelector<HTMLElement>('[data-testid="repo-items"]')
      ?.scrollIntoView({ block: "start" });
  }, [listWanted]);
  // What shows on top of the page's start, for the line the sidebar keeps marked.
  const zoomNumber =
    zoomKey !== null && info !== undefined && zoomKey.startsWith(`${info.key}#`)
      ? Number(zoomKey.slice(info.key.length + 1))
      : null;
  const shownKind =
    zoomNumber !== null ? "session" : sessionOpen ? "own" : sheet?.kind === "issue" ? "item" : null;
  const shownNumber = zoomNumber ?? (sheet?.kind === "issue" ? sheet.number : 0);
  // The latest callback: the router hands out a new one with every change it makes, and telling
  // it again on each would never end.
  const tellShown = useRef(onShown);
  useEffect(() => {
    tellShown.current = onShown;
  });
  useEffect(() => {
    tellShown.current?.(
      shownKind === null
        ? null
        : shownKind === "own"
          ? { kind: "own" }
          : { kind: shownKind, number: shownNumber },
    );
  }, [shownKind, shownNumber]);
  useEffect(
    () => () => {
      tellShown.current?.(null);
    },
    [],
  );
  const counts = useMemo(() => countBuckets(items), [items]);
  // Open work and the done items loaded so far; the chips and the search pick from both.
  const allItems = useMemo(() => [...items, ...closedRows], [items, closedRows]);
  const shownItems = useMemo(
    () => sortItems(filterItems(allItems, settled), sort),
    [allItems, settled, sort],
  );
  // The header counts the open work; while filtering, what the chips let through.
  const doneTotal = Math.max(closed.total, closedRows.length);
  const listTotal = filtering ? poolTotal(counts, doneTotal, settled) : items.length;
  const row = useMemo(
    () =>
      info === undefined
        ? undefined
        : snapshots
            .find((s) => s.account === info.account)
            ?.dashboard.find((r) => r.full_name === info.fullName),
    [snapshots, info],
  );
  // Its rows are not read yet in this run: "loading", never an empty list with zero counts.
  const rowsPending =
    info !== undefined &&
    row === undefined &&
    rowsLoadingFor(snapshots.find((s) => s.account === info.account));
  const sheetLinks = useMemo(
    () => (sheet === null ? [] : itemLinks(sheet, row?.pulls ?? [], items)),
    [sheet, row, items],
  );
  // Where the issue in the sheet stands with the autopilot: its place in the queue, or that it
  // was just created here (#37 of the report sat third in the queue, unnoticed).
  const sheetCreated =
    sheet !== null &&
    created !== null &&
    sheet.kind === "issue" &&
    sheet.account === created.account &&
    sheet.repo === created.repo &&
    sheet.number === created.number;
  const sheetStanding =
    sheet?.kind !== "issue"
      ? null
      : itemStanding(
          workspace.readModel,
          { account: sheet.account, repo: sheet.repo },
          sheet.number,
          sheetCreated,
        );
  const sheetStatus = [
    sheetCreated
      ? t("board.newIssueReady", { number: String(sheet.number), title: sheet.title })
      : null,
    sheetStanding === null ? null : standingText(sheetStanding),
  ]
    .filter((part) => part !== null)
    .join(" ");
  const sheetQuestion =
    sheet !== null &&
    sheet.kind === "issue" &&
    snapshots.some(
      (s) =>
        s.account === sheet.account &&
        s.questions.some((q) => q.repo === sheet.repo && q.number === sheet.number),
    );
  const toggleBucket = (bucket: Bucket) => {
    setFilter((f) => ({
      ...f,
      buckets: f.buckets.includes(bucket)
        ? f.buckets.filter((b) => b !== bucket)
        : [...f.buckets, bucket],
    }));
  };

  const account = info === undefined ? "" : (workspace.accountLabels.get(info.account) ?? "");
  const inView = useMemo(
    () =>
      info === undefined
        ? []
        : effectiveReadModel.filter(
            (r) => r.account_id === info.account && r.full_name === info.fullName,
          ),
    [effectiveReadModel, info],
  );
  const repoFocusWait = useMemo(() => focusWait(inView), [inView]);
  const repoFocusHeld = useMemo(() => focusHeld(inView), [inView]);
  const listResetKey = `${repoKey ?? ""}|${settled.query}|${settled.buckets.join(",")}|${sort}`;
  // The toolbar (#2368): settings, "Draft a reply" and "New task" stay visible; what is used less
  // often waits under "More", always in this order.
  const moreEntries: readonly MenuEntry[] = [
    {
      key: "bug",
      label: t("bugReport.open"),
      icon: "bug",
      action: () => {
        setNewTask("bug");
      },
    },
    {
      key: "files",
      label: t("files.open"),
      icon: "folder",
      action: () => {
        setFilesRepo(repoKey);
      },
    },
    {
      key: "instruct",
      label: t("workers.repoInstruct"),
      icon: "send",
      action: () => {
        setInstructionRepo(repoKey);
      },
    },
  ];

  return (
    <section
      ref={page}
      className="overview repo-view"
      aria-labelledby={`${uid}-title`}
      data-testid="repo"
    >
      {backLabel !== null && (
        <button
          type="button"
          className="repo-view__back"
          onClick={onBack}
          onFocus={() => {
            backFocused.current = true;
          }}
          onBlur={(event) => {
            if (event.relatedTarget !== null) backFocused.current = false;
          }}
          data-testid="repo-back"
        >
          <Icon name="back" />
          {backLabel}
        </button>
      )}
      <header className="repo-view__head" data-testid="repo-head">
        <div className="repo-view__identity">
          <h1
            ref={title}
            className="overview__title"
            id={`${uid}-title`}
            tabIndex={-1}
            data-testid="repo-title"
          >
            {info === undefined ? (
              t("overview.repoTitle")
            ) : (
              <>
                {/* A long name breaks after the owner's slash, not inside a word (#356). */}
                <span className="repo-view__owner">{info.owner}/</span>
                <wbr />
                {info.name}
              </>
            )}
          </h1>
          {info !== undefined && (
            <p className="overview__meta" data-testid="repo-meta">
              {[info.forge, account].filter((part) => part !== "").join(" · ")}
            </p>
          )}
          {info !== undefined && (
            // State and switch in the head (#1075): the compact layouts show no sidebar row.
            <AutopilotSwitch account={info.account} repo={info.fullName} state={info.state} />
          )}
        </div>
        {info !== undefined && (
          <div className="repo-view__head-actions">
            {onOpenSettings !== undefined && (
              <Button
                variant="secondary"
                className="repo-view__settings"
                aria-label={t("repoSettings.openFor", { repo: info.fullName })}
                title={t("repoSettings.openFor", { repo: info.fullName })}
                ref={settingsButton}
                onClick={() => {
                  settingsOpenedFor = repoKey;
                  onOpenSettings(info.account, info.fullName);
                }}
                data-testid="repo-settings"
              >
                <Icon name="settings" />
              </Button>
            )}
            <Button
              variant="secondary"
              className="repo-view__action"
              title={t("inquiry.open")}
              onClick={() => {
                openInquiry(repoKey);
              }}
              data-testid="repo-inquiry"
            >
              <Icon name="chat" />
              <span className="repo-view__action-label">{t("inquiry.open")}</span>
            </Button>
            <MenuButton
              entries={moreEntries}
              testId="repo-more"
              buttonClass="button button--secondary repo-view__action"
              buttonLabel={t("overview.headMoreFor", { repo: info.fullName })}
              buttonTitle={t("overview.headMoreFor", { repo: info.fullName })}
            >
              <Icon name="more" />
              <span className="repo-view__action-label" aria-hidden="true">
                {t("overview.headMore")}
              </span>
            </MenuButton>
            <Button
              variant="primary"
              onClick={() => {
                setNewTask("task");
              }}
              data-testid="repo-task-new"
            >
              <Icon name="plus" />
              {t("board.newIssue")}
            </Button>
          </div>
        )}
      </header>
      {info !== undefined && newTask === null && (
        <PausedIdeaHint
          account={info.account}
          repo={info.fullName}
          onOpen={() => {
            setToInterview(true);
            setNewTask("task");
          }}
        />
      )}
      {instructionRepo === repoKey && info !== undefined && (
        <RepoInstructionDialog
          key={repoKey}
          account={info.account}
          repo={info.fullName}
          repos={workspace.readModel}
          onClose={() => {
            setInstructionRepo(null);
          }}
        />
      )}
      {filesRepo === repoKey && info !== undefined && (
        <FileBrowser
          key={repoKey}
          copy={{ account: info.account, repo: info.fullName }}
          onClose={() => {
            setFilesRepo(null);
          }}
        />
      )}
      {newTask !== null && info !== undefined && (
        <NewTaskDialog
          mode={newTask}
          interview={toInterview}
          target={{
            account: info.account,
            repo: info.fullName,
            forge: accounts.find((a) => a.id === info.account)?.kind,
            releases: plannedReleases(workspace.readModel, info.account, info.fullName),
          }}
          onDone={(task) => {
            setNewTask(null);
            setToInterview(false);
            const fresh: NewTask = {
              account: info.account,
              repo: info.fullName,
              number: task.number,
              title: task.title,
              url: task.html_url,
              at: Date.now(),
            };
            setCreated(fresh);
            // The sheet is the confirmation: it stays until closed, unlike a note that fades,
            // and says where the task stands (#882).
            setSheet(withCreated([], fresh, fresh)[0] ?? null);
            // The list and the queue have it once the sync and the classifier have read it.
            requestSync();
            retryRepoPoll().catch(() => undefined);
          }}
          onClose={() => {
            setNewTask(null);
            setToInterview(false);
          }}
        />
      )}

      {!workspace.loaded ? (
        <div className="repo-view__loading" data-testid="repo-loading">
          <LoadLine what="repos" pending />
        </div>
      ) : info === undefined ? (
        <EmptyState data-testid="repo-missing">{t("overview.repoMissing")}</EmptyState>
      ) : (
        <>
          <Attention account={info.account} testId="repo-attention" />
          {blockade !== null && (
            <BlockadeNotice account={info.account} repo={info.fullName} blockade={blockade} />
          )}
          {onOpenSettings !== undefined && (
            <BranchNotice
              account={info.account}
              repo={info.fullName}
              onOpenSettings={() => {
                onOpenSettings(info.account, info.fullName, "merging");
              }}
            />
          )}
          <RepoSessions
            scope={{ account: info.account, repo: info.fullName }}
            readModel={workspace.readModel}
            now={now}
            actions={(tile) => <SessionSteering tile={tile} />}
            onZoom={setSessionOpen}
            onSession={setZoomKey}
            openSession={sessionWanted}
            onSessionOpened={sessionOpened}
            resetRequest={resetRequest}
            onOpenItem={openItem}
            showQueue={false}
          />
          {!sessionOpen && rowsPending && (
            <div className="repo-view__loading" data-testid="repo-rows-loading">
              <LoadLine what="repos" pending />
            </div>
          )}
          {!sessionOpen && !rowsPending && (
            <>
              <RepoItemList
                items={shownItems}
                total={listTotal}
                withDone={includesDone(settled)}
                doneOnly={settled.buckets.length === 1 && settled.buckets[0] === "closed"}
                closed={{
                  loaded: closedRows.length,
                  more: closed.more,
                  loading: closed.loading,
                  error: closed.error,
                  onLoadMore: closed.loadMore,
                }}
                filtering={filtering}
                words={words}
                sort={sort}
                onSort={setSort}
                now={now}
                onOpen={setSheet}
                priorityNames={repoPriority}
                resetKey={listResetKey}
                onOpenAll={
                  onOpenIssues === undefined
                    ? undefined
                    : () => {
                        onOpenIssues(info.account, info.fullName);
                      }
                }
                notice={
                  repoFocusHeld.length === 0 && repoFocusWait === null ? null : (
                    <div className="repo-items__focus-notes">
                      {repoFocusHeld.map((view) => (
                        <FocusHeldCard key={view.key} view={view} onOpen={openItem} />
                      ))}
                      {repoFocusWait !== null && (
                        <p
                          className="repo-items__focus-wait"
                          title={t("releaseFocus.queueTip")}
                          data-testid="repo-queue-focus"
                        >
                          {focusWaitText(repoFocusWait)}
                        </p>
                      )}
                    </div>
                  )
                }
                onClear={() => {
                  setFilter(EMPTY_ITEM_FILTER);
                }}
                filters={
                  <div className="repo-view__filters">
                    <div className="repo-view__find" role="search" data-testid="repo-search">
                      <span className="repo-view__find-icon" aria-hidden="true">
                        <Icon name="search" />
                      </span>
                      <SearchField
                        className="repo-view__search"
                        value={filter.query}
                        label={t("repoItems.searchLabel")}
                        placeholder={t("repoItems.searchPlaceholder")}
                        onChange={(value) => {
                          setFilter((f) => ({ ...f, query: value }));
                        }}
                        status={filtering ? tp("repoItems.matches", shownItems.length) : null}
                        testId="repo-search-input"
                      />
                    </div>
                    <SummaryChips
                      counts={counts}
                      done={closed}
                      active={filter.buckets}
                      onToggle={toggleBucket}
                    />
                  </div>
                }
              />
            </>
          )}
          {sheet !== null && (
            <RepoItemSheet
              key={sheet.id}
              item={items.find((i) => i.id === sheet.id) ?? sheet}
              priorityNames={repoPriority}
              releases={plannedReleases(workspace.readModel, sheet.account, sheet.repo)}
              links={sheetLinks}
              accountLabel={account === "" ? sheet.account : account}
              questionWaiting={sheetQuestion}
              status={sheetStatus}
              now={now}
              onAnswer={() => {
                const target = { account: sheet.account, repo: sheet.repo, number: sheet.number };
                setSheet(null);
                onOpenQuestion(target);
              }}
              onClose={() => {
                setSheet(null);
              }}
            />
          )}
        </>
      )}
    </section>
  );
}
