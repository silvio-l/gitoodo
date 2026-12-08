// The "Done" group at the end of each repository on the Issues page (#1458): its recently closed
// issues, newest close first, with the close date, "not planned" where the forge records it, and
// the merged pull request that closed it. Closed by default; the list is read from the core only
// once the group opens (or a filter looks for done issues), and "Load more" reads the next page.

import { openUrl } from "../../core/api";
import type { DoneIssue, RepoModel } from "../../core/types";
import { formatDate, formatDateTime, formatDayMonth, t } from "../../i18n";
import { ShareActions } from "../../ui/ShareActions";
import { Icon } from "../../ui/Icon";
import { idPart, type BoardDone } from "./boardModel";
import { closedOn } from "./doneModel";

function Caret({ open }: { readonly open: boolean }) {
  return (
    <span className={open ? "board-caret board-caret--open" : "board-caret"} aria-hidden="true">
      <Icon name="chevron" />
    </span>
  );
}

function DoneRow({
  repo,
  item,
  now,
  onOpen,
}: {
  readonly repo: RepoModel;
  readonly item: DoneIssue;
  readonly now: number;
  readonly onOpen: () => void;
}) {
  const testRepo = idPart(repo.full_name);
  const n = String(item.number);
  const closed = closedOn(item, now);
  const pull = item.pull;
  return (
    <li className="board-item board-item--done">
      <button
        type="button"
        className="board-item__open"
        aria-haspopup="dialog"
        data-testid={`dashboard-orchestrator-done-${testRepo}-${n}`}
        onClick={onOpen}
      >
        <span className="board-item__title">{item.title}</span>
        <span className="board-item__meta">
          <span>#{item.number}</span>
          {closed !== null && (
            <time
              dateTime={closed.date.toISOString()}
              title={t("board.doneClosedHint", { date: formatDateTime(closed.date.getTime()) })}
            >
              {closed.thisYear ? formatDayMonth(closed.date) : formatDate(closed.date)}
            </time>
          )}
          {item.reason === "not_planned" && (
            <span className="board-item__reason">{t("board.doneNotPlanned")}</span>
          )}
          {item.labels.map((label) => (
            <span key={label} className="board-item__label">
              {label}
            </span>
          ))}
        </span>
      </button>
      <div
        className="board-actions"
        role="group"
        aria-label={t("board.itemActions", { item: `${repo.full_name} #${n}` })}
      >
        {pull !== undefined && (
          <button
            type="button"
            className="board-link board-pull__link"
            title={t("control.rowPullHint", { number: String(pull.number) })}
            aria-label={t("control.rowPullHint", { number: String(pull.number) })}
            data-testid={`dashboard-orchestrator-done-pull-${testRepo}-${n}`}
            onClick={() => void openUrl(pull.html_url)}
          >
            {t("control.rowPull", { number: String(pull.number) })}
          </button>
        )}
        <ShareActions
          url={item.html_url}
          title={item.title}
          source="board"
          testIdBase={["board-done", `${testRepo}-${n}`]}
        />
      </div>
    </li>
  );
}

export function DoneGroup({
  node,
  repo,
  id,
  open,
  now,
  onToggle,
  onOpen,
  onMore,
  onRetry,
}: {
  readonly node: BoardDone;
  readonly repo: RepoModel;
  /** The repo's test-id part. */
  readonly id: string;
  readonly open: boolean;
  readonly now: number;
  readonly onToggle: () => void;
  readonly onOpen: (item: DoneIssue) => void;
  readonly onMore: () => void;
  readonly onRetry: () => void;
}) {
  const panel = `board-group-${id}-done`;
  const { state, items } = node;
  const list = state?.list ?? null;
  const loading = state?.loading === true || (open && state === undefined);
  const failed = state !== undefined && state.error !== null;
  // The count once known: "50+" while the forge has more.
  const count = list === null ? null : `${String(items.length)}${node.more ? "+" : ""}`;
  return (
    <div className="board-group board-group--done">
      <h4 className="board-group__heading">
        <button
          type="button"
          className="board-disclosure board-disclosure--group"
          aria-expanded={open}
          aria-controls={panel}
          data-testid={`dashboard-orchestrator-group-toggle-${id}-done`}
          onClick={onToggle}
        >
          <Caret open={open} />
          <span className="orch-readiness orch-readiness--done">{t("board.doneGroup")}</span>
          {count !== null && <span className="board-count">{count}</span>}
        </button>
      </h4>
      {open && (
        <div id={panel}>
          {items.length > 0 && (
            <ul className="board-group__items">
              {items.map((item) => (
                <DoneRow
                  key={item.number}
                  repo={repo}
                  item={item}
                  now={now}
                  onOpen={() => {
                    onOpen(item);
                  }}
                />
              ))}
            </ul>
          )}
          {list?.stale === true && !loading && !failed && (
            <p className="board-done__note" role="status">
              {t("board.doneStale")}
            </p>
          )}
          {loading ? (
            <p
              className="board-done__note"
              role="status"
              data-testid={`dashboard-orchestrator-done-loading-${id}`}
            >
              {t("board.doneLoading")}
            </p>
          ) : failed ? (
            <p
              className="board-done__note"
              role="alert"
              data-testid={`dashboard-orchestrator-done-error-${id}`}
            >
              {t("board.doneError")}{" "}
              <button
                type="button"
                className="board-link"
                data-testid={`dashboard-orchestrator-done-retry-${id}`}
                onClick={onRetry}
              >
                {t("board.doneRetry")}
              </button>
            </p>
          ) : list !== null && items.length === 0 && !node.more ? (
            <p className="board-done__note" data-testid={`dashboard-orchestrator-done-empty-${id}`}>
              {t("board.doneEmpty")}
            </p>
          ) : null}
          {node.more && !loading && !failed && (
            <button
              type="button"
              className="board-link board-done__more"
              data-testid={`dashboard-orchestrator-done-more-${id}`}
              onClick={onMore}
            >
              {t("board.doneMore")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
