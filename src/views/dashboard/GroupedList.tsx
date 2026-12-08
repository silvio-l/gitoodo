// Grouped "Leitstand" (#193): group headers fold and unfold, items open the question or the issue.
// One roving tab stop; arrows, j/k, h/l, Home/End and PageUp/PageDown move like in a tree.

import { useRef, useState, type KeyboardEvent } from "react";
import { openUrl } from "../../core/api";
import { repoNamer } from "../../core/repoNames";
import type { AccountConfig, IssueState } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { treeStep, type GroupBy, type IssueGroup, type IssueItem, type TreeNode } from "./groups";
import type { PullVerdict } from "./model";
import { itemSignals, type SignalKind } from "./signals";
import { Button } from "../../ui/Button";
import { RepoName } from "../../ui/RepoName";

export const STATUS_TEXT: Readonly<Record<IssueState, MessageKey>> = {
  open: "dashboard.statusOpen",
  in_progress: "dashboard.statusInProgress",
  in_review: "dashboard.statusInReview",
  blocked: "dashboard.statusBlocked",
  needs_user: "dashboard.statusNeedsUser",
};

const VERDICT_TEXT: Readonly<Record<PullVerdict, MessageKey>> = {
  failing: "dashboard.checksFailure",
  conflict: "dashboard.mergeConflict",
  running: "dashboard.checksPending",
  blocked: "dashboard.mergeBlocked",
  ready: "dashboard.verdictReady",
  open: "dashboard.verdictOpen",
};

const GATE: Readonly<Record<PullVerdict, string>> = {
  failing: "failure",
  conflict: "failure",
  running: "pending",
  blocked: "none",
  ready: "success",
  open: "none",
};

export const GROUP_BY_TEXT: Readonly<Record<GroupBy, MessageKey>> = {
  signal: "dashboard.groupBySignal",
  status: "dashboard.groupByStatus",
  repo: "dashboard.groupByRepo",
  account: "dashboard.groupByAccount",
  counts: "dashboard.groupByCounts",
};

export const SIGNAL_TEXT: Readonly<Record<SignalKind, MessageKey>> = {
  question: "dashboard.signalQuestion",
  blocked: "dashboard.signalBlocked",
  ci: "dashboard.signalCi",
  stale: "dashboard.signalStale",
};

/** Test ids must stay ASCII-safe and stable: the NUL separator becomes a dash. */
export function idPart(key: string): string {
  return key.split("\u0000").join("-");
}

/** Tree keys for a list whose nodes carry `data-tree`, `data-kind` and `data-group`. */
export function onTreeKeyDown(
  event: KeyboardEvent<HTMLElement>,
  list: HTMLElement | null,
  onToggle: (key: string, expand: boolean) => void,
): void {
  if (list === null || event.altKey || event.ctrlKey || event.metaKey) return;
  const elements = [...list.querySelectorAll<HTMLElement>("[data-tree]")];
  const index = elements.indexOf(event.target as HTMLElement);
  if (index === -1) return;
  const nodes: TreeNode[] = elements.map((el) => ({
    kind: el.dataset["kind"] === "group" ? "group" : "item",
    group: el.dataset["group"] ?? "",
    expanded: el.getAttribute("aria-expanded") === "true",
  }));
  const rtl = getComputedStyle(list).direction === "rtl";
  const move = treeStep(event.key, nodes, index, rtl);
  if (move === null) return;
  event.preventDefault();
  if ("focus" in move) elements[move.focus]?.focus();
  else onToggle(move.toggle, move.expand);
}

export function accountLabel(id: string, accounts: readonly AccountConfig[]): string {
  return accounts.find((a) => a.id === id)?.label ?? id;
}

function groupName(
  group: IssueGroup,
  accounts: readonly AccountConfig[],
  repoName: (repo: string) => string,
): string {
  if (group.kind === "status") return t(STATUS_TEXT[group.value as IssueState]);
  if (group.kind === "account") return accountLabel(group.value, accounts);
  if (group.kind === "signal") return t(SIGNAL_TEXT[group.value as SignalKind]);
  return repoName(group.value);
}

/** Status and labels per issue row (#201). */
export interface ItemLabels {
  /** The result of the last status or label change on an issue. */
  readonly note: (item: IssueItem) => string | undefined;
  readonly open: (item: IssueItem) => void;
}

/** Comment, answer and close per issue row (#200). */
export interface ItemIssue {
  /** The result of the last comment on an issue. */
  readonly note: (item: IssueItem) => string | undefined;
  readonly open: (item: IssueItem) => void;
}

function Item({
  item,
  by,
  tabbable,
  labels,
  issue,
  repoName,
  onFocus,
}: {
  readonly item: IssueItem;
  readonly by: Exclude<GroupBy, "counts">;
  readonly tabbable: boolean;
  readonly labels: ItemLabels | undefined;
  readonly issue: ItemIssue | undefined;
  /** Short repo name, or the full one where another listed repo shares it (#1165). */
  readonly repoName: (repo: string) => string;
  readonly onFocus: () => void;
}) {
  const { openDetail } = useRouter();
  const status = t(STATUS_TEXT[item.status]);
  const where = `${repoName(item.repo)} #${String(item.number)}`;
  const pull =
    item.pull === null
      ? null
      : t("dashboard.itemPull", {
          number: item.pull.pull.number,
          state: t(VERDICT_TEXT[item.pull.verdict]),
        });
  const signals = itemSignals(item);
  const parts = [item.title, where, status, pull, ...signals.map((s) => t(SIGNAL_TEXT[s]))];
  const action = item.question ? t("dashboard.openQuestion") : t("dashboard.openInBrowser");
  const loud = item.pull?.verdict === "failing" || item.pull?.verdict === "conflict";
  const id = `${item.account}-${item.repo}-${String(item.number)}`;
  const notes = [labels?.note(item), issue?.note(item)].filter((n) => n !== undefined);
  const note = notes.length > 0 ? notes.join(" ") : undefined;
  return (
    // Focus anywhere in the row, its "Status" and "Edit" buttons included, makes the row the
    // list's tab stop, so Shift+Tab back into the list lands on it (#337).
    <li role="none" className="dash-item-row" onFocus={onFocus}>
      <button
        type="button"
        role="treeitem"
        data-tree=""
        data-kind="item"
        tabIndex={tabbable ? 0 : -1}
        className={`dash-item dash-item--${item.status}`}
        aria-label={`${parts.filter((p) => p !== null).join(", ")}, ${action}`}
        title={item.title}
        onClick={() => {
          if (item.question) {
            openDetail({ account: item.account, repo: item.repo, number: item.number });
          } else {
            void openUrl(item.url);
          }
        }}
        data-testid={`dashboard-item-${id}`}
      >
        <span className="dash-item__dot" aria-hidden="true" />
        <span className="dash-item__text">
          <span className="dash-item__title">{item.title}</span>
          <span className="dash-item__meta">
            {by === "repo" ? `#${String(item.number)}` : where}
            {by !== "status" && ` · ${status}`}
          </span>
          {item.pull !== null && (
            <span className={`dash-item__pull${loud ? " dash-item__pull--loud" : ""}`}>
              <span
                className={`dash-pull__gate dash-pull__gate--${GATE[item.pull.verdict]}`}
                aria-hidden="true"
              />
              <span className="dash-item__pull-text">{pull}</span>
            </span>
          )}
          {signals.length > 0 && (
            <span className="dash-item__signals" aria-hidden="true">
              {signals.map((kind) => (
                <span
                  key={kind}
                  className={`dash-signal-mark dash-signal-mark--${kind}`}
                  data-testid={`dashboard-item-signal-${kind}-${id}`}
                >
                  {t(SIGNAL_TEXT[kind])}
                </span>
              ))}
            </span>
          )}
        </span>
      </button>
      {labels !== undefined && (
        <Button
          variant="secondary"
          className="dash-item__labels"
          tabIndex={tabbable ? 0 : -1}
          aria-label={t("dashboard.labelsActionLabel", { issue: where })}
          onClick={() => {
            labels.open(item);
          }}
          data-testid={`dashboard-item-labels-${id}`}
        >
          {t("dashboard.labelsAction")}
        </Button>
      )}
      {issue !== undefined && (
        <Button
          variant="secondary"
          className="dash-item__issue"
          tabIndex={tabbable ? 0 : -1}
          aria-label={t("dashboard.issueActionsLabel", { issue: where })}
          onClick={() => {
            issue.open(item);
          }}
          data-testid={`dashboard-item-act-${id}`}
        >
          {t("dashboard.issueActions")}
        </Button>
      )}
      {note !== undefined && (
        <p className="dash-item__note" role="status" data-testid={`dashboard-item-note-${id}`}>
          {note}
        </p>
      )}
    </li>
  );
}

export function GroupedList({
  groups,
  by,
  collapsed,
  accounts,
  labels,
  issue,
  repoName: names,
  onToggle,
}: {
  readonly groups: readonly IssueGroup[];
  readonly by: Exclude<GroupBy, "counts">;
  readonly collapsed: readonly string[];
  readonly accounts: readonly AccountConfig[];
  readonly labels?: ItemLabels;
  readonly issue?: ItemIssue;
  /** Names repos among all listed ones (#1165); without it, among the repos of `groups`. */
  readonly repoName?: (repo: string) => string;
  readonly onToggle: (key: string, expand: boolean) => void;
}) {
  const listRef = useRef<HTMLUListElement>(null);
  const [active, setActive] = useState<string | null>(null);
  const folded = new Set(collapsed);
  const nodeKeys = groups.flatMap((g) => [
    `g:${g.key}`,
    ...(folded.has(g.key) ? [] : g.items.map((i) => `i:${i.key}`)),
  ]);
  const current = active !== null && nodeKeys.includes(active) ? active : (nodeKeys[0] ?? null);
  const repoName = names ?? repoNamer(groups.flatMap((g) => g.items.map((i) => i.repo)));

  return (
    <ul
      ref={listRef}
      className="dash-groups"
      role="tree"
      aria-label={t("dashboard.groupsLabel")}
      onKeyDown={(event) => {
        onTreeKeyDown(event, listRef.current, onToggle);
      }}
      data-testid="dashboard-groups"
    >
      {groups.map((group) => {
        const open = !folded.has(group.key);
        const name = groupName(group, accounts, repoName);
        const headKey = `g:${group.key}`;
        const id = `${group.kind}-${idPart(group.key)}`;
        const account =
          group.kind === "repo" && group.account !== null && accounts.length > 1
            ? accountLabel(group.account, accounts)
            : null;
        return (
          <li key={group.key} role="none" className="dash-group">
            <button
              type="button"
              role="treeitem"
              data-tree=""
              data-kind="group"
              data-group={group.key}
              tabIndex={current === headKey ? 0 : -1}
              className={`dash-group__head dash-group__head--${group.kind === "status" || group.kind === "signal" ? group.value : "plain"}`}
              aria-expanded={open}
              aria-label={tp("dashboard.groupCount", group.items.length, { name })}
              title={group.kind === "repo" ? group.value : undefined}
              onFocus={() => {
                setActive(headKey);
              }}
              onClick={() => {
                onToggle(group.key, !open);
              }}
              data-testid={`dashboard-group-${id}`}
            >
              <span className="dash-quiet__chevron dash-group__chevron" aria-hidden="true" />
              <span className="dash-group__name">
                {group.kind === "repo" ? <RepoName name={name} /> : name}
              </span>
              {account !== null && <span className="dash-group__account">{account}</span>}
              <span className="dash-group__count" aria-hidden="true">
                {group.items.length}
              </span>
            </button>
            {open && (
              <ul
                role="group"
                className="dash-group__items"
                data-testid={`dashboard-group-items-${id}`}
              >
                {group.items.map((item) => {
                  const itemKey = `i:${item.key}`;
                  return (
                    <Item
                      key={item.key}
                      item={item}
                      by={by}
                      tabbable={current === itemKey}
                      labels={labels}
                      issue={issue}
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
  );
}
