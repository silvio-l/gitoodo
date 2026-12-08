import { rowsLoading } from "../../state/loading";
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { LoadLine } from "../shell/LoadLine";
import { openUrl, reopenIssue, type IssueTarget } from "../../core/api";
import { repoNamer } from "../../core/repoNames";
import { RepoName } from "../../ui/RepoName";
import type { AccountConfig, ChecksState, LabelCount, Mergeable } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { applyDashboard } from "../../core/listFilter";
import { useGroupPrefs, useViewPrefs } from "../../state/listPrefs";
import { useRouter } from "../../state/router";
import { useAnswered } from "../../state/answered";
import { useNow, useSync } from "../../state/sync";
import { showFirstSyncSkeleton } from "../../state/syncStatus";
import { FilterBar, FilterEmpty, accountOptions } from "../../ui/FilterBar";
import { clearAll, repoOptions, tallyRepos } from "../../ui/filterBarModel";
import { moveGridFocus } from "../../ui/listNav";
import { currentOpener } from "../../ui/modalDialog";
import { Notice } from "../../ui/Notice";
import { ViewHeader } from "../../ui/ViewHeader";
import {
  buildDashboard,
  headline,
  labelTone,
  pullItems,
  rowOpen,
  splitQuiet,
  stackHeight,
  withRows,
  type DashboardRow,
  type HeadlinePart,
  type PullItem,
  type PullVerdict,
} from "./model";
import { LabelDialog, type LabelTarget } from "./LabelDialog";
import { failingChecks } from "../overview/overviewModel";
import { questionSignal } from "./asks";
import {
  GROUP_BY_TEXT,
  GroupedList,
  SIGNAL_TEXT,
  accountLabel as accountName,
  idPart,
  onTreeKeyDown,
  type ItemIssue,
  type ItemLabels,
} from "./GroupedList";
import { IssueDialog, type IssueDialogTarget } from "./IssueDialog";
import { CLOSE_ERROR_KEYS, errorText } from "../detail/errors";
import { ErrorBar } from "../../ui/ErrorBar";
import {
  SIGNAL_KINDS,
  countSignals,
  groupBySignal,
  withSignal,
  type SignalCounts,
  type SignalKind,
} from "./signals";
import {
  GROUP_BYS,
  groupItems,
  groupPulls,
  issueItems,
  itemHeadline,
  toggleGroup,
  togglePulls,
  type PullPrefs,
} from "./groups";
import { SearchBar } from "./SearchBar";
import { Throughput } from "./Throughput";
import {
  EMPTY_QUICK_FILTER,
  activeQuickFilters,
  applyQuickFilter,
  loadQuickFilter,
  pruneRepos,
  saveQuickFilter,
  type QuickFilter,
} from "./search";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ListRow } from "../../ui/ListRow";
import { BoardNav, useBoardPage } from "./BoardNav";
import { BOARD_PAGE_HINT, BOARD_PAGE_LABEL } from "./boardPages";
import { boardFailing, snapshotIssueRepos } from "./boardModel";
import { workerKey } from "./terminal";
import "./DashboardView.css";

const LABEL_TEXT: Readonly<Record<string, MessageKey>> = {
  ready: "dashboard.labelReady",
  "in-progress": "dashboard.labelInProgress",
  "in-review": "dashboard.labelReview",
  blocked: "dashboard.labelBlocked",
  "needs-human": "dashboard.labelMine",
};

/** Known labels translated; others shown by the part after the scope ("status:x" -> "x"). */
function labelText(label: string): string {
  const key = LABEL_TEXT[label];
  if (key !== undefined) return t(key);
  return label.slice(label.indexOf(":") + 1).replace(/-/g, " ");
}

function headlineText(parts: readonly HeadlinePart[]): string {
  return parts
    .map((part) => {
      switch (part.kind) {
        case "blocked":
          return tp("dashboard.headlineBlocked", part.count);
        case "inProgress":
          return tp("dashboard.headlineInProgress", part.count);
        case "open":
          return tp("dashboard.headlineOpen", part.count);
        case "quiet":
          return t("dashboard.headlineQuiet");
      }
    })
    .join(", ");
}

/** Zero reads as a quiet dash, so the eye only stops at real numbers. */
function shownCount(count: number): string {
  return count === 0 ? "\u2013" : String(count);
}

/** Up to three stacked logo bars; nothing for zero (the count shows the dash). */
function Stack({ label, count }: { readonly label: string; readonly count: number }) {
  const height = stackHeight(count);
  return (
    <span className={`dash-stack dash-stack--${labelTone(label)}`} aria-hidden="true">
      {Array.from({ length: height }, (_, i) => (
        <span className="dash-stack__bar" key={i} />
      ))}
    </span>
  );
}

function Cell({
  row,
  label,
  cell,
}: {
  readonly row: DashboardRow;
  readonly label: string;
  readonly cell: LabelCount | null;
}) {
  const count = cell?.open ?? 0;
  const testId = `dashboard-cell-${row.account}-${row.repo}-${label}`;
  const content = (
    <>
      <Stack label={label} count={count} />
      <span className="dash-cell__count">{shownCount(count)}</span>
    </>
  );
  if (cell === null) {
    return (
      <td className="dash-cell">
        <span className="dash-cell__inner dash-cell__inner--empty" data-testid={testId}>
          {content}
        </span>
      </td>
    );
  }
  return (
    <td className="dash-cell">
      <button
        type="button"
        data-cell=""
        className={`dash-cell__inner dash-cell__inner--${labelTone(label)}${count === 0 ? " dash-cell__inner--zero" : ""}`}
        aria-label={t("dashboard.cellLabel", { repo: row.repo, label: labelText(label), count })}
        title={t("dashboard.cellLabel", { repo: row.repo, label: labelText(label), count })}
        onClick={() => {
          void openUrl(cell.url);
        }}
        data-testid={testId}
      >
        {content}
      </button>
    </td>
  );
}

function RepoHeader({
  row,
  accounts,
  asks,
  repoName,
}: {
  readonly row: DashboardRow;
  readonly accounts: readonly AccountConfig[];
  /** Short repo name, or the full one where another repo shares it (#1165). */
  readonly repoName: (repo: string) => string;
  /** The repo has open questions (answered in "Fragen an mich"). */
  readonly asks: boolean;
}) {
  const account = accounts.find((a) => a.id === row.account);
  const accountLabel = account?.label ?? row.account;
  return (
    <th scope="row" className="dash-repo" title={row.repo}>
      <span className="dash-repo__inner">
        <span
          className={`dash-repo__marker${row.mine > 0 ? " dash-repo__marker--on" : ""}`}
          aria-hidden="true"
        />
        <span className="dash-repo__text">
          <span className="dash-repo__line">
            <span className="dash-repo__name">
              <RepoName name={repoName(row.repo)} />
            </span>
            {asks && (
              <span
                className="dash-repo__asks"
                title={t("dashboard.repoAsks")}
                data-testid={`dashboard-asks-${row.account}-${row.repo}`}
              >
                <span aria-hidden="true">?</span>
                <span className="visually-hidden">, {t("dashboard.repoAsks")}</span>
              </span>
            )}
          </span>
          {row.mine > 0 && <span className="visually-hidden">, {t("dashboard.mine")}</span>}
          <span className="dash-repo__account">
            {accountLabel}
            {row.stale && (
              <span data-testid={`dashboard-stale-${row.account}-${row.repo}`}>
                {" · "}
                {t("dashboard.stale")}
              </span>
            )}
          </span>
        </span>
      </span>
    </th>
  );
}

const CHECKS_TEXT: Readonly<Record<ChecksState, MessageKey>> = {
  success: "dashboard.checksSuccess",
  failure: "dashboard.checksFailure",
  pending: "dashboard.checksPending",
  none: "dashboard.checksNone",
};

const MERGE_TEXT: Readonly<Record<Mergeable, MessageKey>> = {
  yes: "dashboard.mergeYes",
  conflict: "dashboard.mergeConflict",
  blocked: "dashboard.mergeBlocked",
  unknown: "dashboard.mergeUnknown",
};

/** Verdicts that ask for a look: their state words read in full ink. */
const LOUD: ReadonlySet<PullVerdict> = new Set(["failing", "conflict"]);

/** One open pull request: title, linked issues, gate and mergeability; opens it. */
function PullRow({
  item,
  tabbable,
  repoName,
  onFocus,
}: {
  readonly item: PullItem;
  readonly tabbable: boolean;
  readonly repoName: (repo: string) => string;
  readonly onFocus: () => void;
}) {
  const { pull, verdict } = item;
  const checks = t(CHECKS_TEXT[pull.checks]);
  const merge = t(MERGE_TEXT[pull.mergeable]);
  const linked =
    pull.linked_issues.length > 0
      ? t("dashboard.pullCloses", {
          issues: pull.linked_issues.map((n) => `#${String(n)}`).join(", "),
        })
      : null;
  // Which check failed (#337): the first one by name, the rest as "+N".
  const failing = pull.checks === "failure" ? failingChecks(pull, false) : null;
  const failed =
    failing?.first == null
      ? null
      : failing.more > 0
        ? `${failing.first.name} ${tp("overview.checksMore", failing.more)}`
        : failing.first.name;
  const number = `#${String(pull.number)}`;
  const label = t("dashboard.pullLabel", {
    pull: `${repoName(item.repo)} ${number} ${pull.title}`,
    checks: failed === null ? checks : t("overview.kindChecksNamed", { check: failed }),
    merge,
  });
  return (
    <li role="none">
      <button
        type="button"
        role="treeitem"
        data-tree=""
        data-kind="item"
        tabIndex={tabbable ? 0 : -1}
        className={`dash-pull${LOUD.has(verdict) ? " dash-pull--loud" : ""}`}
        aria-label={linked === null ? label : `${label}, ${linked}`}
        title={pull.title}
        onFocus={onFocus}
        onClick={() => {
          void openUrl(pull.html_url);
        }}
        data-testid={`dashboard-pull-${item.account}-${item.repo}-${String(pull.number)}`}
      >
        <span className={`dash-pull__gate dash-pull__gate--${pull.checks}`} aria-hidden="true" />
        <span className="dash-pull__text">
          <span className="dash-pull__title">{pull.title}</span>
          <span className="dash-pull__meta">
            {number}
            {linked !== null && ` · ${linked}`}
            {failed !== null && (
              <>
                {" · "}
                <bdi className="dash-pull__failed">{failed}</bdi>
              </>
            )}
          </span>
        </span>
        <span className="dash-pull__state">
          <span className={`dash-pull__checks dash-pull__checks--${pull.checks}`}>{checks}</span>
          <span className={`dash-pull__merge dash-pull__merge--${pull.mergeable}`}>{merge}</span>
        </span>
      </button>
    </li>
  );
}

/**
 * Open pull requests (#170, #337): a foldable section, grouped by repo like the issue list; the
 * repo with the most urgent pull request leads. Section and repo folds are remembered.
 */
function Pulls({
  items,
  prefs,
  accounts,
  repoName,
  onToggle,
}: {
  readonly items: readonly PullItem[];
  readonly prefs: PullPrefs;
  readonly accounts: readonly AccountConfig[];
  readonly repoName: (repo: string) => string;
  /** `key` null folds or unfolds the whole section. */
  readonly onToggle: (key: string | null, expand: boolean) => void;
}) {
  const headingId = useId();
  const listId = useId();
  const listRef = useRef<HTMLUListElement>(null);
  const [active, setActive] = useState<string | null>(null);
  if (items.length === 0) return null;
  const open = !prefs.folded;
  const groups = groupPulls(items);
  const folded = new Set(prefs.collapsed);
  const nodeKeys = groups.flatMap((g) => [
    `g:${g.key}`,
    ...(folded.has(g.key) ? [] : g.items.map((i) => `i:${i.key}`)),
  ]);
  const current = active !== null && nodeKeys.includes(active) ? active : (nodeKeys[0] ?? null);
  return (
    <section className="dash-pulls" aria-labelledby={headingId} data-testid="dashboard-pulls">
      <h3 className="dash-pulls__title" id={headingId} data-testid="dashboard-pulls-title">
        <button
          type="button"
          className="dash-pulls__toggle"
          aria-expanded={open}
          aria-controls={listId}
          onClick={() => {
            onToggle(null, !open);
          }}
          data-testid="dashboard-pulls-toggle"
        >
          <span className="dash-quiet__chevron" aria-hidden="true" />
          {tp("dashboard.pullsTitle", items.length)}
        </button>
      </h3>
      {open && (
        <ul
          ref={listRef}
          id={listId}
          className="dash-groups"
          role="tree"
          aria-label={t("dashboard.pullsGroupsLabel")}
          onKeyDown={(event) => {
            onTreeKeyDown(event, listRef.current, onToggle);
          }}
          data-testid="dashboard-pulls-groups"
        >
          {groups.map((group) => {
            const groupOpen = !folded.has(group.key);
            const name = repoName(group.repo);
            const headKey = `g:${group.key}`;
            const id = idPart(group.key);
            const account = accounts.length > 1 ? accountName(group.account, accounts) : null;
            return (
              <li key={group.key} role="none" className="dash-group">
                <button
                  type="button"
                  role="treeitem"
                  data-tree=""
                  data-kind="group"
                  data-group={group.key}
                  tabIndex={current === headKey ? 0 : -1}
                  className="dash-group__head dash-group__head--plain"
                  aria-expanded={groupOpen}
                  aria-label={tp("dashboard.pullGroupCount", group.items.length, { name })}
                  title={group.repo}
                  onFocus={() => {
                    setActive(headKey);
                  }}
                  onClick={() => {
                    onToggle(group.key, !groupOpen);
                  }}
                  data-testid={`dashboard-pulls-group-${id}`}
                >
                  <span className="dash-quiet__chevron dash-group__chevron" aria-hidden="true" />
                  <span className="dash-group__name">
                    <RepoName name={name} />
                  </span>
                  {account !== null && <span className="dash-group__account">{account}</span>}
                  <span className="dash-group__count" aria-hidden="true">
                    {group.items.length}
                  </span>
                </button>
                {groupOpen && (
                  <ul
                    role="group"
                    className="dash-group__items"
                    data-testid={`dashboard-pulls-group-items-${id}`}
                  >
                    {group.items.map((item) => {
                      const itemKey = `i:${item.key}`;
                      return (
                        <PullRow
                          key={item.key}
                          item={item}
                          tabbable={current === itemKey}
                          repoName={repoName}
                          onFocus={() => {
                            setActive(itemKey);
                          }}
                        />
                      );
                    })}
                  </ul>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/**
 * "Braucht dich" (#237): how many questions wait, the tray number; leads to "Fragen an mich",
 * where they are listed and answered. No per-question rows here.
 */
function Asks({
  count,
  tasks,
  approvals,
}: {
  readonly count: number;
  readonly tasks: number;
  readonly approvals: number;
}) {
  const { showTab } = useRouter();
  if (count === 0 && tasks === 0 && approvals === 0) return null;
  // Tasks and approvals of foreign contributions are named apart, never counted as questions.
  const parts = [
    ...(count > 0 ? [tp("dashboard.asksTitle", count)] : []),
    ...(tasks > 0 ? [tp("tasks.headTasks", tasks)] : []),
    ...(approvals > 0 ? [tp("dashboard.asksApprovals", approvals)] : []),
  ];
  const title = parts.join(" · ");
  return (
    <button
      type="button"
      className="dash-asks"
      aria-label={`${title}, ${t("dashboard.asksOpen")}`}
      onClick={() => {
        showTab("questions");
      }}
      data-testid="dashboard-asks"
    >
      <span className="dash-asks__count" aria-hidden="true">
        ?
      </span>
      <span className="dash-asks__text">{title}</span>
      <span className="dash-asks__chevron" aria-hidden="true" />
    </button>
  );
}

/** Stable key of an issue across syncs: account, repo and number. */
function issueKey(account: string, repo: string, number: number): string {
  return [account, repo, String(number)].join("\u0000");
}

/** The last close from the Leitstand (#200) and its undo. */
interface Undo {
  readonly issue: IssueTarget;
  readonly label: string;
  readonly state: "closed" | "busy" | "reopened";
  readonly error: string | null;
}

function UndoBar({
  undo,
  onReopen,
  onDismiss,
}: {
  readonly undo: Undo;
  readonly onReopen: () => void;
  readonly onDismiss: () => void;
}) {
  const reopen = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    // The closed row is gone; the undo takes the focus so the keyboard user lands next to it.
    reopen.current?.focus();
  }, []);
  const text =
    undo.state === "reopened"
      ? t("dashboard.issueReopened", { issue: undo.label })
      : t("dashboard.issueClosed", { issue: undo.label });
  return (
    <div className="dash-undo" data-testid="dashboard-undo">
      <p className="dash-undo__text" role="status" data-testid="dashboard-undo-text">
        {text}
      </p>
      {undo.state !== "reopened" && (
        <Button
          ref={reopen}
          variant="secondary"
          busy={undo.state === "busy"}
          onClick={onReopen}
          data-testid="dashboard-undo-reopen"
        >
          {undo.state === "busy" ? t("dashboard.issueBusy") : t("dashboard.issueUndo")}
        </Button>
      )}
      <Button
        variant="secondary"
        busy={undo.state === "busy"}
        aria-label={t("dashboard.issueUndoDismiss")}
        onClick={onDismiss}
        data-testid="dashboard-undo-dismiss"
      >
        {t("dashboard.issueUndoOk")}
      </Button>
      {undo.error !== null && <ErrorBar message={undo.error} testId="dashboard-undo-error" />}
    </div>
  );
}

function Skeleton() {
  const rows = ["a", "b", "c"] as const;
  return (
    <div className="dash-skeleton" aria-busy="true" data-testid="dashboard-skeleton">
      {/* What loads and how far (#1421); the rows below are only the list's shape. */}
      <LoadLine what="board" pending />
      <div className="dash-skeleton__heading shimmer" aria-hidden="true" />
      {rows.map((id) => (
        <div className="dash-skeleton__row" key={id} aria-hidden="true">
          <span className="dash-skeleton__line shimmer" />
          <span className="dash-skeleton__cells shimmer" />
        </div>
      ))}
    </div>
  );
}

/**
 * "Braucht dich" counters (#194): one per signal kind over the shown issues; pressing one filters
 * the list to it, pressing it again shows everything.
 */
function Signals({
  counts,
  active,
  onSelect,
}: {
  readonly counts: SignalCounts;
  readonly active: SignalKind | null;
  readonly onSelect: (kind: SignalKind | null) => void;
}) {
  const quiet = SIGNAL_KINDS.every((kind) => counts[kind] === 0);
  return (
    <div
      className="dash-signals"
      role="group"
      aria-label={t("dashboard.signalsLabel")}
      data-testid="dashboard-signals"
    >
      <span className="dash-signals__title" aria-hidden="true">
        {t("dashboard.groupBySignal")}
      </span>
      {quiet ? (
        <span className="dash-signals__quiet" data-testid="dashboard-signals-quiet">
          {t("dashboard.signalsQuiet")}
        </span>
      ) : (
        SIGNAL_KINDS.map((kind) => {
          const pressed = active === kind;
          const name = t(SIGNAL_TEXT[kind]);
          return (
            <button
              key={kind}
              type="button"
              className={`dash-signal dash-signal--${kind}`}
              aria-pressed={pressed}
              aria-label={t("dashboard.signalFilterLabel", { name, count: counts[kind] })}
              disabled={counts[kind] === 0 && !pressed}
              onClick={() => {
                onSelect(pressed ? null : kind);
              }}
              data-testid={`dashboard-signal-${kind}`}
            >
              <span className="dash-signal__dot" aria-hidden="true" />
              <span className="dash-signal__count" aria-hidden="true">
                {counts[kind]}
              </span>
              <span className="dash-signal__name" aria-hidden="true">
                {name}
              </span>
            </button>
          );
        })
      )}
      {active !== null && (
        <button
          type="button"
          className="dash-signals__clear"
          onClick={() => {
            onSelect(null);
          }}
          data-testid="dashboard-signal-clear"
        >
          {t("dashboard.signalShowAll")}
        </button>
      )}
    </div>
  );
}

/** "Leitstand": open issues per repo and status label, each count a button to the list. */
export function DashboardView() {
  const { loaded, snapshots, accounts, neverSynced, counts, progress } = useSync();
  const { isAnswered } = useAnswered();
  const { openSettings, openDetail, board: boardRoute, takeBoardFilter } = useRouter();
  const pages = useBoardPage("direct");
  const { page } = pages;
  const tableRef = useRef<HTMLTableElement>(null);
  const quietId = useId();
  const [showQuiet, setShowQuiet] = useState(false);
  // Search and quick filters (#195) narrow the grouped list; stored locally, so a switch to
  // "Fragen an mich" and back or a new window keeps them (#1393).
  const [quickFilter, setQuickFilter] = useState<QuickFilter>(loadQuickFilter);
  useEffect(() => {
    saveQuickFilter(quickFilter);
  }, [quickFilter]);
  // The counter filter of "Braucht dich" (#194) holds only for this visit of the view.
  const [signalFilter, setSignalFilter] = useState<SignalKind | null>(null);
  // The pull request page narrowed to failing pull requests without an issue (the overview
  // tile's second line); for this visit only, like the signal filter.
  const [unlinkedOnly, setUnlinkedOnly] = useState(false);
  // A deep link from the overview's checks tile (#743): Work shows the CI signal, the same filter
  // as the "Checks rot" counter, or the pull request page its failing pulls without an issue.
  // Applied while rendering; direct mode has no readiness states to filter by. The router then
  // forgets the link, so a later mount keeps the user's filters.
  const pendingFilter = boardRoute.filter;
  const [linked, setLinked] = useState(-1);
  if (pendingFilter !== null && linked !== boardRoute.request) {
    setLinked(boardRoute.request);
    if (pendingFilter === "failing") {
      setSignalFilter("ci");
      setQuickFilter(EMPTY_QUICK_FILTER);
    } else if (typeof pendingFilter === "object" && "repo" in pendingFilter) {
      setSignalFilter(null);
      setQuickFilter(EMPTY_QUICK_FILTER);
    }
    setUnlinkedOnly(pendingFilter === "failing-unlinked");
  }
  // Short repo names, or full ones where two owners share a name (#1165).
  const repoName = useMemo(
    () => repoNamer(snapshots.flatMap((s) => s.dashboard.map((row) => row.full_name))),
    [snapshots],
  );
  const [groupPrefs, updateGroupPrefs] = useGroupPrefs();
  // Status and labels (#201): the open dialog, its trigger for focus, and the last result per issue.
  const [labelTarget, setLabelTarget] = useState<{ target: LabelTarget; key: string } | null>(null);
  const labelTrigger = useRef<HTMLElement | null>(null);
  const [labelNotes, setLabelNotes] = useState<ReadonlyMap<string, string>>(() => new Map());
  const closeLabels = () => {
    setLabelTarget(null);
    labelTrigger.current?.focus();
    labelTrigger.current = null;
  };
  const itemLabels: ItemLabels = {
    note: (item) => labelNotes.get(issueKey(item.account, item.repo, item.number)),
    open: (item) => {
      labelTrigger.current = currentOpener();
      setLabelTarget({
        target: {
          issue: { account: item.account, repo: item.repo, number: item.number, kind: "issue" },
          label: `${repoName(item.repo)} #${String(item.number)}`,
          status: item.status,
        },
        key: issueKey(item.account, item.repo, item.number),
      });
    },
  };
  // Comment and close from the Leitstand (#200): the open dialog, notes per issue, the undo.
  const [issueTarget, setIssueTarget] = useState<{
    target: IssueDialogTarget;
    key: string;
  } | null>(null);
  const issueTrigger = useRef<HTMLElement | null>(null);
  const [issueNotes, setIssueNotes] = useState<ReadonlyMap<string, string>>(() => new Map());
  const [undo, setUndo] = useState<Undo | null>(null);
  const closeIssueDialog = (refocus: boolean) => {
    setIssueTarget(null);
    if (refocus) issueTrigger.current?.focus();
    issueTrigger.current = null;
  };
  const itemIssue: ItemIssue = {
    note: (item) => issueNotes.get(issueKey(item.account, item.repo, item.number)),
    open: (item) => {
      issueTrigger.current = currentOpener();
      setIssueTarget({
        target: {
          issue: { account: item.account, repo: item.repo, number: item.number, kind: "issue" },
          label: `${repoName(item.repo)} #${String(item.number)}`,
          title: item.title,
          question: item.question && !item.answered,
        },
        key: issueKey(item.account, item.repo, item.number),
      });
    },
  };
  const reopen = () => {
    if (undo?.state !== "closed") return;
    const current = undo;
    setUndo({ ...current, state: "busy", error: null });
    reopenIssue(current.issue).then(
      () => {
        setUndo({ ...current, state: "reopened", error: null });
      },
      (err: unknown) => {
        setUndo({ ...current, state: "closed", error: errorText(err, CLOSE_ERROR_KEYS) });
      },
    );
  };
  const now = useNow();
  const { prefs, setPrefs, ctx, known } = useViewPrefs("dashboard", accounts, snapshots, now);
  // The tile counted every synced repo: the link clears the repo filters so the page shows the
  // same number, and the list switches from the counts table to the signal groups.
  useEffect(() => {
    if (pendingFilter === null) return;
    if (pendingFilter === "failing" || pendingFilter === "failing-unlinked") {
      setPrefs({ ...prefs, filter: clearAll() });
    } else if (typeof pendingFilter === "object" && "repo" in pendingFilter) {
      setPrefs({
        ...prefs,
        filter: {
          ...clearAll(),
          repos: [
            { account_id: pendingFilter.repo.account, full_name: pendingFilter.repo.fullName },
          ],
        },
      });
    }
    if (pendingFilter === "failing" && groupPrefs.by === "counts") {
      updateGroupPrefs({ ...groupPrefs, by: "signal" });
    }
    takeBoardFilter();
  }, [pendingFilter, takeBoardFilter, groupPrefs, updateGroupPrefs, prefs, setPrefs]);
  // Failing pull requests without an issue, by the board's own rule (boardModel).
  const unlinkedPulls = useMemo(
    () => boardFailing(snapshotIssueRepos(snapshots), snapshots).unlinkedPulls,
    [snapshots],
  );
  const all = useMemo(() => buildDashboard(snapshots, accounts), [snapshots, accounts]);
  const dashboard = useMemo(
    () => withRows(all, applyDashboard(all.rows, prefs, ctx)),
    [all, prefs, ctx],
  );
  const asks = useMemo(
    () => questionSignal(loaded ? counts : null, snapshots, isAnswered),
    [loaded, counts, snapshots, isAnswered],
  );
  const repos = useMemo(
    () =>
      repoOptions(
        known,
        tallyRepos(all.rows, (r) => ({ account_id: r.account, full_name: r.repo }), rowOpen),
        prefs.filter.repos,
      ),
    [known, all, prefs.filter.repos],
  );

  const firstSync = showFirstSyncSkeleton({
    loaded,
    complete: progress.complete && !rowsLoading(snapshots),
    hasAccounts: accounts.length > 0,
    hasData: all.rows.length > 0,
    neverSynced,
    anySnapshotSynced: snapshots.some((s) => s.synced),
  });

  let body;
  if (firstSync) {
    body = <Skeleton />;
  } else if (accounts.length === 0) {
    body = (
      <Notice
        testId="dashboard-no-account"
        title={t("dashboard.noAccountTitle")}
        text={t("dashboard.noAccountText")}
        action={{
          label: t("dashboard.addAccount"),
          onClick: () => {
            openSettings();
          },
          testId: "dashboard-add-account",
        }}
      />
    );
  } else if (
    all.rows.length === 0 ||
    (all.labels.length === 0 && all.rows.every((r) => r.issues.length === 0))
  ) {
    body = (
      <Notice
        testId="dashboard-empty"
        title={t("dashboard.emptyTitle")}
        text={t("dashboard.emptyText")}
      />
    );
  } else {
    const { labels, rows, totals } = dashboard;
    const { active, quiet } = splitQuiet(rows);
    const by = groupPrefs.by;
    const quick = pruneRepos(quickFilter, new Set(rows.map((r) => r.key)));
    const items = issueItems(rows, snapshots, isAnswered);
    const signalCounts = countSignals(items);
    const selectSignal = (kind: SignalKind | null) => {
      setSignalFilter(kind);
      if (kind !== null && by === "counts") updateGroupPrefs({ ...groupPrefs, by: "signal" });
      // A counter on the default subpage leads to the list it filters (#729).
      if (kind !== null && page !== "work") pages.select("work");
    };
    let main: ReactNode;
    if (rows.length === 0) {
      main = (
        <FilterEmpty
          view="dashboard"
          onReset={() => {
            setPrefs({ ...prefs, filter: clearAll() });
          }}
        />
      );
    } else if (by !== "counts") {
      const signalShown = withSignal(items, signalFilter);
      const shown = applyQuickFilter(signalShown, quick, accounts);
      const groups = by === "signal" ? groupBySignal(shown) : groupItems(shown, by, accounts);
      main =
        groups.length === 0 &&
        by === "signal" &&
        signalFilter === null &&
        groupBySignal(signalShown).length === 0 ? (
          <Notice
            testId="dashboard-no-signals"
            title={t("dashboard.noSignalsTitle")}
            text={t("dashboard.noSignalsText")}
          />
        ) : groups.length === 0 && signalShown.length > 0 ? (
          <Notice
            testId="dashboard-search-empty"
            title={t("dashSearch.emptyTitle")}
            text={t("dashSearch.emptyText")}
            action={{
              label: t("dashSearch.emptyReset"),
              onClick: () => {
                setQuickFilter(EMPTY_QUICK_FILTER);
              },
              testId: "dashboard-search-empty-reset",
            }}
          />
        ) : groups.length === 0 ? (
          <Notice
            testId="dashboard-no-issues"
            title={t("dashboard.noIssuesTitle")}
            text={t("dashboard.noIssuesText")}
          />
        ) : (
          <GroupedList
            groups={groups}
            by={by}
            collapsed={groupPrefs.collapsed[by]}
            accounts={accounts}
            labels={itemLabels}
            issue={itemIssue}
            repoName={repoName}
            onToggle={(key, expand) => {
              updateGroupPrefs(toggleGroup(groupPrefs, key, expand));
            }}
          />
        );
    }
    const renderRow = (row: DashboardRow) => (
      <tr key={row.key} data-grid-row="" data-testid={`dashboard-row-${row.account}-${row.repo}`}>
        <RepoHeader
          row={row}
          accounts={accounts}
          asks={asks.repos.has(row.key)}
          repoName={repoName}
        />
        {labels.map((label, i) => (
          <Cell key={label} row={row} label={label} cell={row.cells[i] ?? null} />
        ))}
      </tr>
    );
    main ??= (
      <table
        ref={tableRef}
        className="dash-table"
        aria-label={t("dashboard.tableLabel")}
        onKeyDown={(event) => {
          moveGridFocus(event, tableRef.current);
        }}
        data-testid="dashboard-table"
      >
        <thead>
          <tr>
            <th scope="col" className="dash-repo dash-repo--head">
              <span className="visually-hidden">{t("dashboard.repo")}</span>
            </th>
            {labels.map((label) => (
              <th
                scope="col"
                key={label}
                className={`dash-col dash-col--${labelTone(label)}`}
                title={label}
              >
                {labelText(label)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {active.map(renderRow)}
          {quiet.length > 0 && (
            <tr data-grid-row="" className="dash-quiet-row">
              <td colSpan={labels.length + 1}>
                <button
                  type="button"
                  data-cell=""
                  className="dash-quiet"
                  aria-expanded={showQuiet}
                  aria-controls={quietId}
                  onClick={() => {
                    setShowQuiet((v) => !v);
                  }}
                  data-testid="dashboard-quiet-toggle"
                >
                  <span className="dash-quiet__chevron" aria-hidden="true" />
                  {showQuiet ? t("dashboard.hideQuiet") : tp("dashboard.showQuiet", quiet.length)}
                </button>
              </td>
            </tr>
          )}
        </tbody>
        {quiet.length > 0 && (
          <tbody
            id={quietId}
            className="dash-quiet-rows"
            hidden={!showQuiet}
            data-testid="dashboard-quiet-rows"
          >
            {showQuiet && quiet.map(renderRow)}
          </tbody>
        )}
        <tfoot>
          <tr>
            <th scope="row" className="dash-repo dash-repo--total">
              {t("dashboard.total")}
            </th>
            {labels.map((label, i) => (
              <td
                key={label}
                className={`dash-total dash-total--${labelTone(label)}${(totals[i] ?? 0) === 0 ? " dash-total--zero" : ""}`}
                aria-label={t("dashboard.totalLabel", {
                  label: labelText(label),
                  count: totals[i] ?? 0,
                })}
                data-testid={`dashboard-total-${label}`}
              >
                {shownCount(totals[i] ?? 0)}
              </td>
            ))}
          </tr>
        </tfoot>
      </table>
    );
    const allPulls = pullItems(rows);
    const pulls = unlinkedOnly
      ? allPulls.filter((p) => unlinkedPulls.has(workerKey(p.account, p.repo, p.pull.number)))
      : allPulls;
    const loudPulls = allPulls.filter((p) => LOUD.has(p.verdict)).length;
    const filtered = rows.length < all.rows.length;
    const nowPage = (
      <div className="dash-now" data-testid="dashboard-now">
        <p className="dash-now__headline" data-testid="dashboard-headline-text">
          {headlineText(by === "counts" ? headline(dashboard) : itemHeadline(items))}
        </p>
        <Asks count={asks.count} tasks={asks.tasks} approvals={asks.approvals} />
        <Signals counts={signalCounts} active={signalFilter} onSelect={selectSignal} />
        <Throughput rows={dashboard.rows} now={now} />
        {(allPulls.length > 0 || filtered) && (
          <Card as="ul" className="dash-now__links">
            {allPulls.length > 0 && (
              <li>
                <ListRow
                  label={tp("dashboard.pullsTitle", allPulls.length)}
                  value={loudPulls > 0 ? tp("board.pullsLoud", loudPulls) : undefined}
                  trailing="chevron"
                  data-testid="dashboard-now-pulls"
                  onClick={() => {
                    pages.select("pulls");
                  }}
                />
              </li>
            )}
            {filtered && (
              <li>
                <ListRow
                  label={t("board.nowFiltered", { shown: rows.length, total: all.rows.length })}
                  trailing="chevron"
                  data-testid="dashboard-now-filtered"
                  onClick={() => {
                    pages.select("work");
                  }}
                />
              </li>
            )}
          </Card>
        )}
      </div>
    );
    let quickStatus: string | null = null;
    if (by !== "counts" && activeQuickFilters(quick).length > 0) {
      const base = withSignal(items, signalFilter);
      const n = applyQuickFilter(base, quick, accounts).length;
      quickStatus =
        n === 0
          ? t("dashSearch.emptyTitle")
          : t("board.filteredMeta", { shown: n, total: base.length });
    }
    const work = (
      <>
        <FilterBar
          view="dashboard"
          prefs={prefs}
          onChange={setPrefs}
          repos={repos}
          accounts={accountOptions(accounts)}
          count={{ shown: rows.length, total: all.rows.length }}
        />
        {signalFilter !== null && (
          <p className="dash-signal-on" role="status" data-testid="dashboard-signal-active">
            <span>
              {t("board.signalOn", {
                name: t(SIGNAL_TEXT[signalFilter]),
                count: withSignal(items, signalFilter).length,
              })}
            </span>
            <button
              type="button"
              className="dash-signals__clear"
              onClick={() => {
                setSignalFilter(null);
              }}
              data-testid="dashboard-signal-clear-work"
            >
              {t("dashboard.signalShowAll")}
            </button>
          </p>
        )}
        {by !== "counts" && (
          <SearchBar
            filter={quick}
            onChange={setQuickFilter}
            status={quickStatus}
            repos={rows
              .filter((r) => r.issues.length > 0)
              .map((r) => ({ key: r.key, label: r.repo }))}
          />
        )}
        <div
          className="dash-groupby"
          role="group"
          aria-label={t("dashboard.groupBy")}
          data-testid="dashboard-groupby"
        >
          {GROUP_BYS.map((value) => (
            <button
              key={value}
              type="button"
              className="dash-groupby__option"
              aria-pressed={by === value}
              onClick={() => {
                updateGroupPrefs({ ...groupPrefs, by: value });
                if (value === "counts") setSignalFilter(null);
              }}
              data-testid={`dashboard-groupby-${value}`}
            >
              {t(GROUP_BY_TEXT[value])}
            </button>
          ))}
        </div>
        {main}
      </>
    );
    const unlinkedLine = unlinkedOnly && (
      <p className="board-toolbar__count" role="status" data-testid="dashboard-pulls-unlinked">
        <span className="filter-chip board-failing-on">
          <span className="filter-chip__text">{t("board.pullsUnlinked")}</span>
          <button
            type="button"
            className="filter-chip__remove"
            aria-label={t("dashSearch.chipRemove", { name: t("board.pullsUnlinked") })}
            data-testid="dashboard-pulls-unlinked-remove"
            onClick={() => {
              setUnlinkedOnly(false);
            }}
          >
            <span aria-hidden="true">×</span>
          </button>
        </span>
        <span data-testid="dashboard-pulls-unlinked-count">
          {t("board.filteredMeta", { shown: pulls.length, total: allPulls.length })}
        </span>
      </p>
    );
    const pullsPage = (
      <>
        {unlinkedLine}
        {pulls.length === 0 ? (
          <Notice
            testId="dashboard-no-pulls"
            title={t("board.pullsNoneTitle")}
            text={t("board.pullsNoneText")}
          />
        ) : (
          <Pulls
            items={pulls}
            prefs={groupPrefs.pulls}
            accounts={accounts}
            repoName={repoName}
            onToggle={(key, expand) => {
              updateGroupPrefs(togglePulls(groupPrefs, key, expand));
            }}
          />
        )}
      </>
    );
    body = (
      <>
        <BoardNav state={pages} counts={{ pulls: allPulls.length }} />
        <ViewHeader
          className="dash-head"
          testId="dashboard-headline"
          title={t(BOARD_PAGE_LABEL[page])}
          headingRef={pages.heading}
          subtitle={
            page === "work" && by === "counts"
              ? t("dashboard.subtitle")
              : t(page === "now" ? "board.pageNowDirectHint" : BOARD_PAGE_HINT[page])
          }
        />
        <div className={`board-page board-page--direct board-page--${page}`}>
          {page === "now" ? nowPage : page === "pulls" ? pullsPage : work}
        </div>
      </>
    );
  }

  return (
    <div className="dashboard-view" data-testid="dashboard-view">
      {undo !== null && (
        <UndoBar
          key={undo.label}
          undo={undo}
          onReopen={reopen}
          onDismiss={() => {
            setUndo(null);
          }}
        />
      )}
      {body}
      {labelTarget !== null && (
        <LabelDialog
          target={labelTarget.target}
          onClose={closeLabels}
          onDone={(note) => {
            const key = labelTarget.key;
            setLabelNotes((prev) => new Map(prev).set(key, note));
            closeLabels();
          }}
        />
      )}
      {issueTarget !== null && (
        <IssueDialog
          target={issueTarget.target}
          onClose={() => {
            closeIssueDialog(true);
          }}
          onAnswer={() => {
            const { account, repo, number } = issueTarget.target.issue;
            closeIssueDialog(false);
            openDetail({ account, repo, number });
          }}
          onDone={(result) => {
            const { key, target } = issueTarget;
            if (result.kind === "commented") {
              setIssueNotes((prev) => new Map(prev).set(key, result.note));
              closeIssueDialog(true);
            } else {
              closeIssueDialog(false);
              setUndo({ issue: target.issue, label: target.label, state: "closed", error: null });
            }
          }}
        />
      )}
    </div>
  );
}
