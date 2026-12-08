// Search and batch edits in the release view (#1707). The search field and the priority and type
// filters above the tree narrow it to the issues that match; a box on every open issue selects it
// (Space, Shift-click for a range, Cmd/Ctrl+A for all shown ones, Esc clears), and the bar above
// the tree sets the priority, changes labels or moves the selected issues to a release, across
// repos. Each change shows at once and is taken back per issue the forge refuses; above ten issues
// the bar asks first. The note after it says what changed, what was so already and what failed;
// the batch's issues then leave the selection, the refused ones stay for another try (#2054).

import { Fragment, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  assignRelease,
  changeIssuesLabels,
  setIssuesPriority,
  type BatchOutcome,
  type LabelChange,
  type ReleaseDestination,
} from "../../core/api";
import type { PriorityNames } from "../../core/priority";
import type { ReleaseItem } from "../../core/types";
import { t, tp } from "../../i18n";
import { announceRepoPoll } from "../../state/repoWork";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { Picker } from "../../ui/Picker";
import { searchInputProps } from "../../ui/searchInput";
import { WorkingMark } from "../../ui/WorkingMark";
import { useWorkspace } from "../sidebar/workspace";
import type { ReleaseRepoView } from "./release";
import {
  BatchConfirmDialog,
  BatchLabelDialog,
  BatchReleaseDialog,
  changeText,
  releaseOptionText,
  type RepoLabels,
} from "./ReleaseBatchDialogs";
import {
  allItems,
  appliedLabels,
  batchKey,
  batchResult,
  byRepo,
  CONFIRM_ABOVE,
  labelsOfItem,
  DEFAULT_STATE_FILTER,
  DEFAULT_RELEASE_SORT,
  parseReleaseSort,
  RELEASE_SORTS,
  type ReleaseSort,
  filtered,
  inRepos,
  matchesItem,
  narrows,
  NO_RELEASE_FILTER,
  readRepoFilter,
  parseStateFilter,
  placeOf,
  releaseFilterOf,
  releaseFilterValue,
  releaseTitles,
  repoChoices,
  scoped,
  writeRepoFilter,
  STATE_FILTERS,
  type StateFilter,
  repoShows,
  selectedItems,
  selectionAfterBatch,
  selectRange,
  selectShown,
  shownItems,
  toggleOne,
  withPriority,
  type BatchReleaseOption,
  type ReleaseFilter,
  type RepoBatch,
} from "./releaseBatch";
import { fixedReason, PENDING_MS } from "./releaseEdit";
import {
  collapsedFilters,
  repoButtonText,
  SHOWN_ORDER,
  type ToolbarFilter,
} from "./releaseToolbar";
import { ToolbarPopover, useResetFocus, useToolbarFit } from "./ReleaseFilterRow";
import type { IssueType } from "./releasePick";

/** Reads of the report after a batch: at once, then after the classifier's next poll. */
const REREAD_MS = [0, 4_000, 15_000] as const;

const TYPES: readonly (IssueType | "none")[] = [
  "bug",
  "feature",
  "chore",
  "docs",
  "question",
  "report",
  "none",
];

const STATE_TEXT = {
  open: "releaseBatch.stateOpen",
  "in-progress": "releaseBatch.stateInProgress",
  done: "releaseBatch.stateDone",
  all: "releaseBatch.stateAll",
} as const;

/** The state filter is a view setting and stays across visits; the other filters do not. */
const STATE_FILTER_KEY = "gitoodo.release.stateFilter";

function readStateFilter(): StateFilter {
  try {
    return parseStateFilter(localStorage.getItem(STATE_FILTER_KEY));
  } catch {
    return DEFAULT_STATE_FILTER;
  }
}

const SORT_TEXT = {
  queue: "releaseBatch.sortQueue",
  priority: "releaseBatch.sortPriority",
  number: "releaseBatch.sortNumber",
  newest: "releaseBatch.sortNewest",
} as const;

/** The sort is a view setting too (#1716). */
const SORT_KEY = "gitoodo.release.sort";

function readSort(): ReleaseSort {
  try {
    return parseReleaseSort(localStorage.getItem(SORT_KEY));
  } catch {
    return DEFAULT_RELEASE_SORT;
  }
}

function writeSort(sort: ReleaseSort): void {
  try {
    localStorage.setItem(SORT_KEY, sort);
  } catch {
    // Private mode or full storage: the sort only forgets.
  }
}

function writeStateFilter(state: StateFilter): void {
  try {
    localStorage.setItem(STATE_FILTER_KEY, state);
  } catch {
    // Private mode or full storage: the filter only forgets.
  }
}

const TYPE_TEXT = {
  bug: "releasePick.typeBug",
  feature: "releasePick.typeFeature",
  chore: "releasePick.typeChore",
  docs: "releasePick.typeDocs",
  question: "releasePick.typeQuestion",
  report: "releasePick.typeReport",
  none: "releasePick.typeNone",
} as const;

/** A filter of the row: as shown in the row, and under its label in "Filter (n)". */
interface ToolbarControl {
  readonly active: boolean;
  readonly inline: ReactNode;
  readonly inPanel: ReactNode;
}

/** What the tree reads of the search and the selection. */
export interface TreeBatch {
  readonly narrowing: boolean;
  /** Limited to some repos (#1844): with none of them left, the tree says so. */
  readonly scoped: boolean;
  /** How each list is ordered (#1716). */
  readonly sort: ReleaseSort;
  readonly names: PriorityNames;
  readonly shows: (repo: ReleaseRepoView, item: ReleaseItem) => boolean;
  /** The labels an issue shows: a batch change until the report has it, else the report's. */
  readonly labelsOf: (repo: ReleaseRepoView, item: ReleaseItem) => readonly string[];
  readonly isSelected: (key: string) => boolean;
  /** A click, Space or Cmd/Ctrl-click (`toggle`) or Shift-click (`range`, over `order`). */
  readonly onSelect: (key: string, how: "toggle" | "range", order: readonly string[]) => void;
  readonly onSelectAll: () => void;
  /** Esc: `false` when nothing was selected, so the key goes on. */
  readonly onClear: () => boolean;
}

/** A batch the bar runs, with the selection it was asked for. */
type BatchAction =
  | { readonly kind: "priority"; readonly level: number; readonly batches: readonly RepoBatch[] }
  | {
      readonly kind: "labels";
      readonly change: LabelChange;
      readonly repos: RepoLabels;
      readonly batches: readonly RepoBatch[];
    }
  | {
      readonly kind: "release";
      readonly option: BatchReleaseOption;
      readonly batches: readonly RepoBatch[];
    };

type BatchDialog =
  | {
      readonly kind: "labels";
      readonly batches: readonly RepoBatch[];
      readonly current: readonly (readonly string[])[];
    }
  | { readonly kind: "release"; readonly batches: readonly RepoBatch[] }
  | { readonly kind: "confirm"; readonly action: BatchAction };

interface LabelOverlay {
  readonly labels: readonly string[];
  readonly at: number;
}

const sameLabels = (a: readonly string[], b: readonly string[]): boolean => {
  const lower = new Set(a.map((l) => l.toLowerCase()));
  return a.length === b.length && b.every((l) => lower.has(l.toLowerCase()));
};

const countOf = (batches: readonly RepoBatch[]): number =>
  batches.reduce((n, b) => n + b.items.length, 0);

/** Where `option` puts the issues of `repo`; `null` when the repo does not plan that release. */
function destinationOf(
  repo: ReleaseRepoView,
  option: BatchReleaseOption,
): ReleaseDestination | null {
  if (option.key === "next") {
    const next = repo.releases?.find((r) => r.next === true);
    return next === undefined ? { kind: "next" } : { kind: "release", id: next.id };
  }
  if (option.key === "none") return { kind: "none" };
  const own = repo.releases?.find((r) => r.title === option.title);
  return own === undefined ? null : { kind: "release", id: own.id };
}

export interface ReleaseBatch {
  readonly tree: TreeBatch;
  /** The repos the tree shows: with a search, only those with a match. */
  readonly repos: readonly ReleaseRepoView[];
  /** The repos the repo filter leaves (#1844): for the summary and "Issues hinzufügen". */
  readonly scope: readonly ReleaseRepoView[];
  /** The search field, the filters and, with a selection, the bar. */
  readonly bar: ReactNode;
  readonly dialogs: ReactNode;
}

/**
 * Search, selection and batch edits over `repos` (the report with the panel's pending changes).
 * `onNote` says what a batch did, `onReport` reads the report again, `onMoved` shows a release
 * move at once (the panel's pending membership).
 */
export function useReleaseBatch({
  repos,
  names,
  onNote,
  onReport,
  onMoved,
}: {
  readonly repos: readonly ReleaseRepoView[];
  readonly names: PriorityNames;
  readonly onNote: (note: string) => void;
  readonly onReport: () => void;
  readonly onMoved: (
    repo: ReleaseRepoView,
    items: readonly ReleaseItem[],
    to: ReleaseDestination,
  ) => void;
}): ReleaseBatch {
  const [filter, setFilter] = useState<ReleaseFilter>(() => ({
    ...NO_RELEASE_FILTER,
    state: readStateFilter(),
    repos: readRepoFilter(localStorage),
  }));
  // Every change goes through here, so the state and repo filters are kept across visits.
  const changeFilter = (next: ReleaseFilter) => {
    if (next.state !== filter.state) writeStateFilter(next.state);
    if (next.repos !== filter.repos) writeRepoFilter(localStorage, next.repos);
    setFilter(next);
  };
  const { accountLabels } = useWorkspace();
  const [sort, setSort] = useState<ReleaseSort>(readSort);
  const changeSort = (next: ReleaseSort) => {
    writeSort(next);
    setSort(next);
  };
  const [selection, setSelection] = useState<ReadonlySet<string>>(() => new Set());
  const [overlays, setOverlays] = useState<ReadonlyMap<string, LabelOverlay>>(() => new Map());
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<BatchDialog | null>(null);
  const anchor = useRef<string | null>(null);
  const rowRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLSpanElement>(null);
  const groupRef = useRef<HTMLSpanElement>(null);
  const foundRef = useRef<HTMLSpanElement>(null);
  const collapsed = useToolbarFit(
    { row: rowRef, search: searchRef, group: groupRef, found: foundRef },
    filtered(filter),
  );
  const afterReset = useResetFocus(rowRef);

  const labelsOf = (repo: ReleaseRepoView, item: ReleaseItem): readonly string[] => {
    const own = labelsOfItem(item);
    const o = overlays.get(batchKey(repo.key, item.number));
    if (o === undefined || Date.now() - o.at > PENDING_MS || sameLabels(own, o.labels)) return own;
    return o.labels;
  };
  const shows = (repo: ReleaseRepoView, item: ReleaseItem) =>
    matchesItem(item, labelsOf(repo, item), filter, names, placeOf(repo, item.number));
  const narrowing = narrows(filter);
  const scope = useMemo(() => inRepos(repos, filter.repos), [repos, filter.repos]);
  const shownRepos = narrowing ? scope.filter((r) => repoShows(r, shows)) : scope;
  const found =
    narrowing || scoped(filter)
      ? shownRepos.reduce((n, r) => n + allItems(r).filter((i) => shows(r, i)).length, 0)
      : null;
  // Issues of repos the filter hides leave the batch; they are back once the repo is shown again.
  const selected = useMemo(() => selectedItems(scope, selection), [scope, selection]);
  const batches = useMemo(() => byRepo(selected), [selected]);
  const count = selected.length;

  const tree: TreeBatch = {
    narrowing,
    scoped: scoped(filter),
    sort,
    names,
    shows,
    labelsOf,
    isSelected: (key) => selection.has(key),
    onSelect: (key, how, order) => {
      // Read the anchor now: the updater runs later, after it moved to `key`.
      const from = anchor.current;
      setSelection((s) => (how === "range" ? selectRange(s, order, from, key) : toggleOne(s, key)));
      anchor.current = key;
    },
    onSelectAll: () => {
      setSelection((s) =>
        selectShown(
          s,
          shownItems(shownRepos, shows).map((i) => i.key),
        ),
      );
    },
    onClear: () => {
      if (selection.size === 0) return false;
      setSelection(new Set());
      anchor.current = null;
      return true;
    },
  };

  const request = (action: BatchAction) => {
    if (countOf(action.batches) > CONFIRM_ABOVE) setDialog({ kind: "confirm", action });
    else run(action);
  };

  const run = (action: BatchAction) => {
    setDialog(null);
    setBusy(true);
    const before = new Map<string, readonly string[]>();
    for (const { repo, items } of action.batches) {
      for (const item of items) before.set(batchKey(repo.key, item.number), labelsOf(repo, item));
    }
    const changeFor = (repo: ReleaseRepoView, change: LabelChange): LabelChange => ({
      // A label is only added where the repo has it; taking one off works everywhere.
      add:
        action.kind === "labels"
          ? change.add.filter((a) => action.repos.get(repo.key)?.has(a.toLowerCase()) === true)
          : change.add,
      remove: change.remove,
    });
    // Shown at once (rule: the change before the forge's answer).
    if (action.kind !== "release") {
      const at = Date.now();
      setOverlays((m) => {
        const next = new Map(m);
        for (const { repo, items } of action.batches) {
          for (const item of items) {
            const key = batchKey(repo.key, item.number);
            const was = before.get(key) ?? [];
            next.set(key, {
              labels:
                action.kind === "priority"
                  ? withPriority(was, action.level, names)
                  : appliedLabels(was, changeFor(repo, action.change)),
              at,
            });
          }
        }
        return next;
      });
    }
    let fixed = 0;
    const calls = action.batches.map(async ({ repo, items }) => {
      const numbers = items.map((i) => i.number);
      const failAll = (): BatchOutcome[] => numbers.map((number) => ({ number }));
      try {
        if (action.kind === "priority") {
          return {
            repo: repo.key,
            outcomes: await setIssuesPriority(repo.accountId, repo.fullName, numbers, action.level),
          };
        }
        if (action.kind === "labels") {
          const change = changeFor(repo, action.change);
          if (change.add.length === 0 && change.remove.length === 0) {
            return { repo: repo.key, outcomes: numbers.map((number) => ({ number, change })) };
          }
          return {
            repo: repo.key,
            outcomes: await changeIssuesLabels(repo.accountId, repo.fullName, numbers, change),
          };
        }
        // p0 stays in the next release by rule; the rest moves.
        const movable = items.filter((i) => !fixedReason(i.reason));
        fixed += items.length - movable.length;
        const to = destinationOf(repo, action.option);
        if (to === null || movable.length === 0) return { repo: repo.key, outcomes: [] };
        const changed = new Set(
          await assignRelease(
            repo.accountId,
            repo.fullName,
            movable.map((i) => i.number),
            to,
          ),
        );
        onMoved(
          repo,
          movable.filter((i) => changed.has(i.number)),
          to,
        );
        return {
          repo: repo.key,
          outcomes: movable.map((i) => ({
            number: i.number,
            change: changed.has(i.number)
              ? { add: [action.option.title ?? action.option.key], remove: [] }
              : { add: [], remove: [] },
          })),
        };
      } catch {
        return { repo: repo.key, outcomes: failAll() };
      }
    });
    void Promise.all(calls).then((results) => {
      if (action.kind !== "release") {
        const at = Date.now();
        setOverlays((m) => {
          const next = new Map(m);
          for (const { repo, outcomes } of results) {
            for (const o of outcomes) {
              const key = batchKey(repo, o.number);
              // Refused: back to what it was; done: the forge's labels until the report has them.
              if (o.change === undefined) next.delete(key);
              else next.set(key, { labels: appliedLabels(before.get(key) ?? [], o.change), at });
            }
          }
          return next;
        });
      }
      setBusy(false);
      const result = batchResult(results);
      setSelection((s) => selectionAfterBatch(s, action.batches, result));
      onNote(noteOf(action, result, fixed, action.batches.length > 1, repos));
      onReport();
      for (const delay of REREAD_MS) window.setTimeout(announceRepoPoll, delay);
    });
  };

  const onBarKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Escape" || selection.size === 0) return;
    event.preventDefault();
    event.stopPropagation();
    setSelection(new Set());
  };

  const titles = releaseTitles(repos);
  const choices = repoChoices(repos, (account) => accountLabels.get(account) ?? account);
  const releaseValue = releaseFilterValue(filter.release);

  /**
   * A compact filter: its options name it ("All releases"), its label is for screen readers. In
   * "Filter (n)" it stands under a visible label instead.
   */
  const select = <V extends string>(
    id: ToolbarFilter,
    label: string,
    value: V,
    values: readonly { readonly value: V; readonly text: string }[],
    onChange: (value: V) => void,
    active: boolean,
  ): ToolbarControl => {
    const control = (inPanel: boolean) => (
      <select
        id={inPanel ? `release-filter-${id}-more` : undefined}
        className={`input release-batch__select${active ? " release-batch__select--active" : ""}`}
        aria-label={inPanel ? undefined : label}
        title={label}
        value={value}
        onChange={(event) => {
          onChange(event.target.value as V);
        }}
        data-fit={inPanel ? undefined : id}
        data-testid={`release-filter-${id}`}
      >
        {values.map((v) => (
          <option key={v.value} value={v.value}>
            {v.text}
          </option>
        ))}
      </select>
    );
    return {
      active,
      inline: control(false),
      inPanel: (
        <div className="release-batch__more-field">
          <label htmlFor={`release-filter-${id}-more`}>{label}</label>
          {control(true)}
        </div>
      ),
    };
  };

  // The shared picker: searchable, several at once, a chip per chosen repo (#1844).
  const repoPicker = (
    <Picker
      id="release-filter-repo"
      testId="release-filter-repo"
      ariaLabel={t("board.filterRepo")}
      multiple
      allowCustom={false}
      values={filter.repos}
      onChange={(values) => {
        changeFilter({ ...filter, repos: values });
      }}
      options={choices.map((c) => ({ value: c.key, label: c.label, group: "repos" }))}
      placeholder={t("releaseBatch.repoSearch")}
    />
  );
  const repoText = repoButtonText(
    filter.repos,
    (key) => choices.find((c) => c.key === key)?.label,
    { all: t("releaseBatch.repoAll"), count: (n) => tp("releaseBatch.repoCount", n) },
  );

  const controls: Readonly<Record<ToolbarFilter, ToolbarControl>> = {
    // The repo filter as a button the size of its text, its searchable list in a popover.
    repo: {
      active: scoped(filter),
      inline: (
        <ToolbarPopover
          testId="release-filter-repo-toggle"
          label={t("board.filterRepo")}
          title={repoText}
          text={repoText}
          active={scoped(filter)}
          wide
          fit="repo"
          align="button"
        >
          {repoPicker}
        </ToolbarPopover>
      ),
      inPanel: (
        <div className="release-batch__more-field">
          <label htmlFor="release-filter-repo">{t("board.filterRepo")}</label>
          {repoPicker}
        </div>
      ),
    },
    state: select(
      "state",
      t("releaseBatch.filterState"),
      filter.state,
      STATE_FILTERS.map((st) => ({ value: st, text: t(STATE_TEXT[st]) })),
      (v) => {
        changeFilter({ ...filter, state: v });
      },
      filter.state !== DEFAULT_STATE_FILTER,
    ),
    release: select(
      "release",
      t("releaseBatch.filterRelease"),
      // A chosen release that no longer exists still shows as chosen until it is reset.
      releaseValue,
      [
        { value: "", text: t("releaseBatch.releaseAll") },
        { value: "next", text: t("releaseBatch.releaseNext") },
        { value: "later", text: t("releaseBatch.releaseLater") },
        { value: "none", text: t("releaseMenu.none") },
        ...[
          ...titles,
          ...(filter.release?.kind === "title" && !titles.includes(filter.release.title)
            ? [filter.release.title]
            : []),
        ].map((title) => ({ value: `title:${title}`, text: title })),
      ],
      (v) => {
        changeFilter({ ...filter, release: releaseFilterOf(v) });
      },
      filter.release !== null,
    ),
    priority: select(
      "priority",
      t("releasePick.filterPriority"),
      filter.priority === null ? "" : String(filter.priority),
      [
        { value: "", text: t("releaseBatch.priorityAll") },
        ...[0, 1, 2, 3].map((p) => ({
          value: String(p),
          text: t("releasePick.priorityHint", { n: p }),
        })),
      ],
      (v) => {
        changeFilter({ ...filter, priority: v === "" ? null : Number(v) });
      },
      filter.priority !== null,
    ),
    type: select(
      "type",
      t("releasePick.filterType"),
      filter.type ?? "",
      [
        { value: "", text: t("releaseBatch.typeAll") },
        ...TYPES.map((ty) => ({ value: ty, text: t(TYPE_TEXT[ty]) })),
      ],
      (v) => {
        changeFilter({ ...filter, type: v === "" ? null : v });
      },
      filter.type !== null,
    ),
    sort: select(
      "sort",
      t("releaseBatch.sort"),
      sort,
      RELEASE_SORTS.map((so) => ({ value: so, text: t(SORT_TEXT[so]) })),
      changeSort,
      sort !== DEFAULT_RELEASE_SORT,
    ),
  };

  const foundText =
    found === null
      ? ""
      : found === 0
        ? t("releaseBatch.noneFound")
        : tp("releaseBatch.found", found);
  const hidden = collapsedFilters(collapsed);
  const hiddenActive = hidden.filter((f) => controls[f].active).length;
  const reset = filtered(filter) && (
    <button
      type="button"
      className="release-batch__link"
      onClick={(event) => {
        // In "Filter (n)" the link goes away with the filters it resets: keep the focus there.
        if (event.currentTarget.closest(".release-batch__popover") !== null) afterReset();
        changeFilter(NO_RELEASE_FILTER);
      }}
      data-fit="reset"
      data-testid="release-filter-reset"
    >
      {t("releasePick.filterReset")}
    </button>
  );
  const more = (
    <ToolbarPopover
      testId="release-filter-more"
      title={t("releaseBatch.moreTitle")}
      text={
        hiddenActive > 0
          ? t("releaseBatch.moreActive", { count: hiddenActive })
          : t("releaseBatch.more")
      }
      active={hiddenActive > 0}
      align="row"
    >
      <div className="release-batch__more">
        {hidden.map((f) => (
          <Fragment key={f}>{controls[f].inPanel}</Fragment>
        ))}
        {reset}
      </div>
    </ToolbarPopover>
  );

  // "Filter (n)" with every active filter counted: the widest it can be, so the fit reserves that.
  const activeCount = SHOWN_ORDER.filter((f) => controls[f].active).length;
  const moreGhost = (
    <span className="release-batch__ghost" aria-hidden="true">
      <span className="input release-batch__toggle" data-fit="more">
        <span className="release-batch__toggle-text">
          {activeCount > 0
            ? t("releaseBatch.moreActive", { count: activeCount })
            : t("releaseBatch.more")}
        </span>
      </span>
    </span>
  );

  const bar = (
    <div className="release-batch" data-testid="release-batch">
      <div className="release-batch__search-row" ref={rowRef}>
        <span className="release-batch__search" ref={searchRef}>
          <Icon name="search" />
          <Input
            type="search"
            {...searchInputProps}
            className="release-batch__query"
            aria-label={t("releaseBatch.search")}
            title={t("releaseBatch.searchHint")}
            placeholder={t("releaseBatch.searchHint")}
            value={filter.query}
            onChange={(event) => {
              changeFilter({ ...filter, query: event.target.value });
            }}
            onKeyDown={(event) => {
              if (event.key !== "Escape" || filter.query === "") return;
              event.preventDefault();
              event.stopPropagation();
              changeFilter({ ...filter, query: "" });
            }}
            data-testid="release-search"
          />
        </span>
        <span className="release-batch__filters" ref={groupRef}>
          {SHOWN_ORDER.filter((f) => !hidden.includes(f)).map((f) => (
            <Fragment key={f}>{controls[f].inline}</Fragment>
          ))}
          {hidden.length > 0 && more}
          {moreGhost}
          {hidden.length === 0 && reset}
        </span>
        <span
          className="release-batch__found"
          role="status"
          ref={foundRef}
          title={foundText === "" ? undefined : foundText}
          data-testid="release-found"
        >
          {foundText}
        </span>
      </div>
      {count > 0 && (
        <div
          className="release-batch__bar"
          role="group"
          aria-label={t("releaseBatch.toolbar")}
          onKeyDown={onBarKey}
          data-testid="release-batch-bar"
        >
          <span className="release-batch__count" role="status" data-testid="release-batch-count">
            {tp("releaseBatch.selected", count)}
          </span>
          <select
            className="input release-batch__select"
            aria-label={t("releaseBatch.setPriority")}
            value=""
            disabled={busy}
            onChange={(event) => {
              const level = Number(event.target.value);
              if (event.target.value !== "") request({ kind: "priority", level, batches });
            }}
            data-testid="release-batch-priority"
          >
            <option value="">{t("releaseBatch.setPriority")}</option>
            {[0, 1, 2, 3].map((p) => (
              <option key={p} value={String(p)}>
                {t("releasePick.priorityHint", { n: p })}
              </option>
            ))}
          </select>
          <Button
            variant="secondary"
            aria-haspopup="dialog"
            busy={busy}
            onClick={() => {
              setDialog({
                kind: "labels",
                batches,
                current: selected.map((s) => labelsOf(s.repo, s.item)),
              });
            }}
            data-testid="release-batch-labels-open"
          >
            <Icon name="tag" />
            {t("releaseBatch.labels")}
          </Button>
          <Button
            variant="secondary"
            aria-haspopup="dialog"
            busy={busy}
            onClick={() => {
              setDialog({ kind: "release", batches });
            }}
            data-testid="release-batch-release-open"
          >
            <Icon name="flag" />
            {t("releaseBatch.release")}
          </Button>
          <button
            type="button"
            className="release-batch__link"
            onClick={() => {
              setSelection(new Set());
              anchor.current = null;
            }}
            data-testid="release-batch-clear"
          >
            {t("releaseBatch.clear")}
          </button>
          {busy && (
            <span className="release-row__work" data-testid="release-batch-busy">
              <WorkingMark />
              {t("releaseBatch.busy")}
            </span>
          )}
        </div>
      )}
    </div>
  );

  const dialogs = (
    <>
      {dialog?.kind === "labels" && (
        <BatchLabelDialog
          batches={dialog.batches}
          current={dialog.current}
          names={names}
          onApply={(change, labels) => {
            setDialog(null);
            request({ kind: "labels", change, repos: labels, batches: dialog.batches });
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "release" && (
        <BatchReleaseDialog
          batches={dialog.batches}
          onApply={(option) => {
            setDialog(null);
            request({ kind: "release", option, batches: dialog.batches });
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "confirm" && (
        <BatchConfirmDialog
          count={countOf(dialog.action.batches)}
          text={confirmText(dialog.action)}
          repos={dialog.action.batches.map((b) => b.repo.fullName)}
          onConfirm={() => {
            run(dialog.action);
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
    </>
  );

  return { tree, repos: shownRepos, scope, bar, dialogs };
}

function confirmText(action: BatchAction): string {
  const count = countOf(action.batches);
  if (action.kind === "priority")
    return tp("releaseBatch.confirmPriority", count, { n: action.level });
  if (action.kind === "labels") {
    return tp("releaseBatch.confirmLabels", count, { what: changeText(action.change) });
  }
  return tp("releaseBatch.confirmRelease", count, { title: releaseOptionText(action.option) });
}

/** The note after a batch: what it did, what was so already, what stays and what failed. */
function noteOf(
  action: BatchAction,
  result: ReturnType<typeof batchResult>,
  fixed: number,
  several: boolean,
  repos: readonly ReleaseRepoView[],
): string {
  const parts: string[] = [];
  const done = result.changed;
  if (done > 0 || result.failed.length === 0) {
    if (action.kind === "priority") {
      parts.push(tp("releaseBatch.priorityDone", done, { n: action.level }));
    } else if (action.kind === "labels") {
      parts.push(tp("releaseBatch.labelsDone", done));
    } else if (action.option.key === "none") {
      parts.push(tp("releaseBatch.releaseDoneNone", done));
    } else if (action.option.title === null) {
      parts.push(tp("releaseBatch.releaseDoneNext", done));
    } else {
      parts.push(tp("releaseBatch.releaseDone", done, { title: action.option.title }));
    }
  }
  if (result.unchanged > 0) parts.push(tp("releaseBatch.unchanged", result.unchanged));
  if (fixed > 0) parts.push(tp("releaseBatch.fixed", fixed));
  if (result.failed.length > 0) {
    const name = (key: string) => repos.find((r) => key.startsWith(`${r.key}#`))?.fullName ?? "";
    const list = result.failed
      .map((f) => (several ? `${name(f.key)} #${String(f.number)}` : `#${String(f.number)}`))
      .join(", ");
    parts.push(tp("releaseBatch.failed", result.failed.length, { list }));
  }
  return parts.join(" ");
}
