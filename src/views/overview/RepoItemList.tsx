// The repo page's list of issues and pull requests (#492, #2410): the open work, and done items on
// their chip or in a search, sorted (work order by default), narrowed by the search and the count
// chips, matches marked, showing the first 15 rows by default with expand/collapse and a link to
// "All repositories" → Issues. Rules live in ./repoItems.ts.

import { memo, useId, useState, type CSSProperties, type ReactNode } from "react";
import { formatAge, t } from "../../i18n";
import { WorkingMark } from "../../ui/WorkingMark";
import { WorkKindMark, workKindName } from "../../ui/WorkKindMark";
import { Icon } from "../../ui/Icon";
import { Notice } from "../../ui/Notice";
import { ErrorBar } from "../../ui/ErrorBar";
import { errorText } from "../detail/errors";
import { EmptyState } from "../../ui/EmptyState";
import { HostWaitReason } from "../dashboard/ControlPanel";
import { overlapWaitHint } from "../dashboard/overlapWait";
import {
  INITIAL_ROWS,
  MORE_ROWS,
  SORT_KEYS,
  bodySnippet,
  highlight,
  matchedInBodyOnly,
  rowLabels,
  type RepoItem,
  type SortKey,
} from "./repoItems";
import type { MessageKey } from "../../i18n";
import type { PriorityNames } from "../../core/priority";
import { ReleaseAssignButton } from "../dashboard/ReleaseAssign";
import { ReleaseMemberChip } from "../dashboard/ReleaseMemberChip";
import { memberRelease } from "../dashboard/releaseMembers";
import { focusTag } from "../dashboard/releaseFocus";
import { useWorkspace } from "../sidebar/workspace";
import type { ReadModel } from "../../core/types";
import { PriorityActions, priorityStepOf, takePriorityStep } from "./PriorityActions";
import { ORPHAN_TEXT } from "./careModel";

/**
 * The width (in `ch`) of the release chips' slot: the longest release title among the open issues
 * shown, with room for the flag and the padding; 0 when none is in a release.
 */
function releaseSlot(readModel: ReadModel["repos"], items: readonly RepoItem[]): number {
  let longest = 0;
  for (const item of items) {
    if (item.kind !== "issue" || item.bucket === "closed") continue;
    const repo = readModel.find((r) => r.account_id === item.account && r.full_name === item.repo);
    const issue = repo?.issues.find((i) => i.number === item.number);
    const title =
      repo === undefined || issue === undefined ? undefined : memberRelease(repo, issue)?.title;
    if (title !== undefined) longest = Math.max(longest, title.length);
  }
  return longest === 0 ? 0 : longest + 5;
}

const SORT_TEXT: Readonly<Record<SortKey, MessageKey>> = {
  queue: "repoItems.sortQueue",
  updated: "repoItems.sortUpdated",
  created: "repoItems.sortCreated",
  number: "repoItems.sortNumber",
  priority: "repoItems.sortPriority",
};

/** What a queued row of a non-worker kind waits for, said on hover and to assistive technology. */
function queueKindHint(kind: NonNullable<RepoItem["queueKind"]>): string | undefined {
  if (kind === "triage") return t("workers.kindTriageHint");
  return kind === "resolver" ? t("workers.kindResolverHint") : undefined;
}

/** The age line of a done item: done (issue), merged or closed unmerged (pull). */
function doneText(item: RepoItem, now: number): string {
  const age = formatAge(Math.max(0, now - (item.closedAt ?? item.updated)));
  if (item.kind === "issue") return t("repoItems.doneAgo", { age });
  return t(item.merged === true ? "repoItems.mergedAgo" : "repoItems.closedAgo", { age });
}

/** The state an open row's mark shows, as words. */
function stateText(item: RepoItem): string {
  switch (item.bucket) {
    case "inProgress":
      return t("repoItems.stateInProgress");
    case "review":
      return t("repoItems.stateReview");
    case "blocked":
      return t("repoItems.stateBlocked");
    case "leftBehind":
      return t("repoItems.stateLeftBehind");
    default:
      return t("repoItems.stateOpen");
  }
}

/** `text` with every search match in a <mark>. */
function Highlighted({
  text,
  words,
}: {
  readonly text: string;
  readonly words: readonly string[];
}) {
  return (
    <>
      {highlight(text, words).map((seg) =>
        seg.hit ? (
          <mark key={seg.start} className="repo-items__hit">
            {seg.text}
          </mark>
        ) : (
          <span key={seg.start}>{seg.text}</span>
        ),
      )}
    </>
  );
}

const ItemRow = memo(function ItemRow({
  item,
  words,
  now,
  onOpen,
  priorityNames,
  showRank,
}: {
  readonly item: RepoItem;
  readonly words: readonly string[];
  readonly now: number;
  readonly onOpen: (item: RepoItem) => void;
  readonly priorityNames: PriorityNames | null;
  readonly showRank: boolean;
}) {
  const kind = t(item.kind === "pull" ? "repoItems.kindPull" : "repoItems.kindIssue");
  const snippet = matchedInBodyOnly(item, words) ? bodySnippet(item.body, words) : null;
  const done = item.bucket === "closed";
  // Only open issues the orchestrator takes have a dispatch priority to move.
  const names = item.kind === "issue" && !done ? priorityNames : null;
  // The name carries what the marks and the meta line show: state, place, age and labels (#1094).
  const base = t(done ? "repoItems.rowLabelDone" : "repoItems.rowLabel", {
    kind,
    number: item.number,
    title: item.title,
  });
  const age = done
    ? doneText(item, now)
    : item.updated > 0
      ? formatAge(Math.max(0, now - item.updated))
      : "";
  // Worked on outside the release focus: the same tag as the worker tile.
  const { readModel } = useWorkspace();
  const outside =
    item.kind === "issue" && item.bucket === "inProgress"
      ? focusTag(
          readModel.find((r) => r.account_id === item.account && r.full_name === item.repo),
          item.number,
        )
      : null;
  const rank = showRank && item.queuePlace !== undefined ? item.queuePlace : null;
  const queueKind =
    item.queueKind !== undefined && item.queueKind !== "worker" ? item.queueKind : null;
  const queueKindLabel = queueKind === null ? null : workKindName(queueKind);
  const { shown: visibleLabels, hidden: hiddenLabels } = rowLabels(item.labels, words);
  const orphan = item.orphan === undefined ? null : ORPHAN_TEXT[item.orphan];
  const rowName = [
    done ? base : base + " – " + stateText(item),
    rank === null ? "" : t("repoItems.queueRank", { place: rank }),
    queueKindLabel ?? "",
    item.boosted === true ? t("workers.queueBoosted") : "",
    age,
    ...item.labels,
    outside === null ? "" : `${outside.label}: ${outside.hint}`,
    orphan !== null ? t(orphan.label) : item.outsideCare === true ? t("repoItems.outsideCare") : "",
  ]
    .filter((part) => part !== "")
    .join(", ");
  const target = { account: item.account, repo: item.repo, number: item.number, kind: item.kind };
  const rowTint = queueKind === null ? "" : " kind-tint";
  return (
    <li
      className={`${names === null ? "repo-items__plain" : "repo-items__item priority-host"}${rowTint}`}
      data-kind={queueKind ?? undefined}
      onKeyDown={
        names === null
          ? undefined
          : (event) => {
              const step = priorityStepOf(event);
              if (step === null) return;
              event.preventDefault();
              takePriorityStep(target, item.labels, step, names);
            }
      }
    >
      <div className="repo-items__main">
        <button
          type="button"
          className={`repo-items__row repo-items__row--${item.kind}${
            done ? " repo-items__row--done" : ""
          }`}
          aria-label={rowName}
          title={overlapWaitHint(item.overlapWait)}
          onClick={() => {
            onOpen(item);
          }}
          data-testid={`repo-item-${item.id}`}
        >
          {showRank && (
            <span
              className="repo-items__rank"
              aria-hidden="true"
              title={rank === null ? undefined : t("repoItems.queueRank", { place: rank })}
            >
              {rank === null ? "" : String(rank)}
            </span>
          )}
          {done ? (
            <span className="repo-items__done" aria-hidden="true">
              <Icon
                name={item.kind === "issue" ? "check" : item.merged === true ? "merged" : "close"}
              />
            </span>
          ) : item.kind === "issue" && item.bucket === "inProgress" && item.checks !== "failure" ? (
            <WorkingMark testId={`repo-item-working-${item.id}`} />
          ) : (
            <span
              className={`repo-items__mark repo-items__mark--${item.bucket}${
                item.checks === "failure" ? " repo-items__mark--failing" : ""
              }`}
              aria-hidden="true"
            />
          )}
          <span className="repo-items__text">
            <span className="repo-items__title">
              <bdi>
                <Highlighted text={item.title} words={words} />
              </bdi>
            </span>
            <span className="repo-items__meta">
              <span className="repo-items__number">
                <Highlighted text={`#${String(item.number)}`} words={words} />
              </span>
              {item.kind === "pull" && <span className="repo-items__kind">{kind}</span>}
              {queueKind !== null && (
                <WorkKindMark
                  kind={queueKind}
                  title={queueKindHint(queueKind)}
                  decorative
                  testId={`repo-item-kind-${item.id}`}
                />
              )}
              {item.boosted === true && (
                <span className="repo-items__boosted">{t("workers.queueBoosted")}</span>
              )}
              {done ? (
                <span data-testid={`repo-item-done-${item.id}`}>{doneText(item, now)}</span>
              ) : (
                item.updated > 0 && <span>{formatAge(Math.max(0, now - item.updated))}</span>
              )}
              {outside !== null && (
                <span
                  className="repo-items__focus"
                  title={outside.hint}
                  data-testid={`repo-item-focus-${item.id}`}
                >
                  {outside.label}
                </span>
              )}
              {orphan !== null && (
                <span
                  className="repo-items__focus"
                  title={t(orphan.hint)}
                  data-testid={`repo-item-orphan-${item.id}`}
                  data-orphan={item.orphan}
                >
                  {t(orphan.label)}
                </span>
              )}
              {orphan === null && item.outsideCare === true && (
                <span
                  className="repo-items__focus"
                  title={t("repoItems.outsideCareHint")}
                  data-testid={`repo-item-care-${item.id}`}
                >
                  {t("repoItems.outsideCare")}
                </span>
              )}
              {visibleLabels.map((label) => (
                <bdi key={label} className="repo-items__label">
                  <Highlighted text={label} words={words} />
                </bdi>
              ))}
              {hiddenLabels.length > 0 && (
                <span className="repo-items__label-more" title={hiddenLabels.join(", ")}>
                  +{hiddenLabels.length}
                </span>
              )}
            </span>
            {snippet !== null && (
              <span className="repo-items__snippet" data-testid={`repo-item-snippet-${item.id}`}>
                <Highlighted text={snippet} words={words} />
              </span>
            )}
          </span>
        </button>
        {item.hostWait != null && (
          <div className="repo-items__wait">
            <HostWaitReason wait={item.hostWait} testId={`repo-item-wait-${item.id}`} />
          </div>
        )}
      </div>
      {names !== null && (
        <PriorityActions
          target={target}
          labels={item.labels}
          names={names}
          testId={`repo-item-priority-${item.id}`}
        />
      )}
      {names !== null && (
        // A slot as wide as the list's longest release: chips line up across rows (#1530).
        <span className="repo-items__release">
          <ReleaseMemberChip
            account={target.account}
            repo={target.repo}
            number={target.number}
            testId={`repo-item-release-chip-${item.id}`}
          />
        </span>
      )}
      {names !== null && (
        <ReleaseAssignButton target={target} testId={`repo-item-release-${item.id}`} />
      )}
    </li>
  );
});

/** The done items' paging, from `useClosedItems`. */
export interface ClosedPaging {
  /** Done items loaded so far. */
  readonly loaded: number;
  readonly more: boolean;
  readonly loading: boolean;
  readonly error: unknown;
  readonly onLoadMore: () => void;
}

export function RepoItemList({
  items,
  total,
  withDone,
  doneOnly,
  closed,
  filtering,
  words,
  sort,
  onSort,
  now,
  onOpen,
  onClear,
  filters,
  notice,
  priorityNames = null,
  resetKey,
  onOpenAll,
}: {
  /** Sorted and filtered. */
  readonly items: readonly RepoItem[];
  /** The header's count: open items, or while filtering those the chips let through. */
  readonly total: number;
  /** Done items are in the list (their chip, or a search). */
  readonly withDone: boolean;
  /** Only the "done" chip is on. */
  readonly doneOnly: boolean;
  readonly closed: ClosedPaging;
  readonly filtering: boolean;
  readonly words: readonly string[];
  readonly sort: SortKey;
  readonly onSort: (sort: SortKey) => void;
  readonly now: number;
  readonly onOpen: (item: RepoItem) => void;
  readonly onClear: () => void;
  /** Search and chips, under the heading they belong to (#926). */
  readonly filters?: ReactNode;
  /** Release-focus notice(s) for this repository, shown between filters and list (#2410). */
  readonly notice?: ReactNode;
  /** The repo's priority labels where the orchestrator works: open issues get the steps. */
  readonly priorityNames?: PriorityNames | null;
  /** Changes when repo, filter or sort changes: collapses the list back to `INITIAL_ROWS`. */
  readonly resetKey?: string;
  /** Opens "All repositories" → Issues filtered to this repository (#2410). */
  readonly onOpenAll?: (() => void) | undefined;
}) {
  const uid = useId();
  const titleId = `${uid}-title`;
  const listId = `${uid}-list`;
  const [limit, setLimit] = useState(INITIAL_ROWS);
  // Reset back to the initial 15 rows only when repo, filter, search or sort changes (not on polls).
  const key = resetKey ?? "";
  const [seenKey, setSeenKey] = useState(key);
  if (seenKey !== key) {
    setSeenKey(key);
    setLimit(INITIAL_ROWS);
  }
  const shown = items.slice(0, limit);
  const rest = items.length - shown.length;
  const expanded = limit > INITIAL_ROWS && items.length > INITIAL_ROWS;
  const showRank = sort === "queue" && shown.some((item) => item.queuePlace !== undefined);
  const { readModel } = useWorkspace();
  const slot = priorityNames === null ? 0 : releaseSlot(readModel, shown);
  const waiting = doneOnly && closed.loaded === 0;

  return (
    <section className="overview__section" aria-labelledby={titleId} data-testid="repo-items">
      <div className="overview__section-head repo-items__head">
        <h2 className="overview__section-title" id={titleId}>
          {t("repoItems.listTitle")}
          <span className="overview__count" data-testid="repo-items-count">
            {filtering ? t("repoItems.shownOf", { shown: items.length, total }) : String(total)}
          </span>
        </h2>
        <div className="repo-items__controls">
          {onOpenAll !== undefined && total > 0 && (
            <button
              type="button"
              className="repo-items__all-link"
              onClick={onOpenAll}
              data-testid="repo-items-all-issues"
            >
              <span>{t("repoItems.openAllIssues")}</span>
              <Icon name="chevron" />
            </button>
          )}
          <label className="repo-items__sort">
            <span>{t("repoItems.sortLabel")}</span>
            <select
              value={sort}
              onChange={(event) => {
                onSort(event.target.value as SortKey);
              }}
              data-testid="repo-items-sort"
            >
              {SORT_KEYS.map((sortKey) => (
                <option key={sortKey} value={sortKey}>
                  {t(SORT_TEXT[sortKey])}
                </option>
              ))}
            </select>
          </label>
        </div>
      </div>
      {filters}
      {notice}
      {withDone && words.length > 0 && closed.more && closed.loaded > 0 && (
        <p className="repo-items__note" data-testid="repo-items-closed-note">
          {t("repoItems.closedSearchNote", { count: closed.loaded })}
        </p>
      )}
      {waiting && closed.loading ? (
        <EmptyState data-testid="repo-items-loading">{t("repoItems.loadingClosed")}</EmptyState>
      ) : waiting && closed.error !== null ? null : total === 0 ? (
        <EmptyState data-testid="repo-items-none">
          {t(doneOnly ? "repoItems.noClosed" : "repoItems.noItems")}
        </EmptyState>
      ) : items.length === 0 ? (
        <Notice
          testId="repo-items-empty"
          title={t("repoItems.emptyTitle")}
          text={t("repoItems.emptyText")}
          action={{ label: t("repoItems.clear"), onClick: onClear, testId: "repo-items-clear" }}
        />
      ) : (
        <>
          <ul
            className={`overview__list repo-items__list${
              priorityNames === null ? "" : " repo-items__list--steps"
            }${slot === 0 ? "" : " repo-items__list--releases"}${
              showRank ? " repo-items__list--ranked" : ""
            }`}
            style={
              slot === 0 ? undefined : ({ "--release-slot": `${String(slot)}ch` } as CSSProperties)
            }
            id={listId}
          >
            {shown.map((item) => (
              <ItemRow
                key={item.id}
                item={item}
                words={words}
                now={now}
                onOpen={onOpen}
                priorityNames={priorityNames}
                showRank={showRank}
              />
            ))}
          </ul>
          {(rest > 0 || expanded) && (
            <div className="repo-items__footer" data-testid="repo-items-footer">
              {rest > 0 && (
                <button
                  type="button"
                  className="repo-items__more"
                  aria-controls={listId}
                  onClick={() => {
                    setLimit((n) => n + MORE_ROWS);
                  }}
                  data-testid="repo-items-more"
                >
                  {t("repoItems.more", { count: Math.min(rest, MORE_ROWS) })}
                </button>
              )}
              {expanded && (
                <button
                  type="button"
                  className="repo-items__more repo-items__more--quiet"
                  aria-controls={listId}
                  onClick={() => {
                    setLimit(INITIAL_ROWS);
                  }}
                  data-testid="repo-items-less"
                >
                  {t("repoItems.less")}
                </button>
              )}
              {rest > 0 && (
                <span className="repo-items__footer-meta" data-testid="repo-items-showing">
                  {t("repoItems.shownOf", { shown: shown.length, total: items.length })}
                </span>
              )}
            </div>
          )}
        </>
      )}
      {withDone && closed.error !== null && (
        <ErrorBar
          message={t("repoItems.loadFailed", { reason: errorText(closed.error) })}
          actionLabel={t("repoItems.retry")}
          onAction={closed.onLoadMore}
          testId="repo-items-closed-error"
        />
      )}
      {withDone && closed.error === null && rest === 0 && closed.loaded > 0 && closed.more && (
        <button
          type="button"
          className="repo-items__more"
          aria-controls={listId}
          // Stays focusable while the next page loads (`aria-disabled`, #1599).
          aria-disabled={closed.loading}
          aria-busy={closed.loading}
          onClick={() => {
            if (!closed.loading) closed.onLoadMore();
          }}
          data-testid="repo-items-load-more"
        >
          {t(closed.loading ? "repoItems.loadingClosed" : "repoItems.loadMore")}
        </button>
      )}
    </section>
  );
}
