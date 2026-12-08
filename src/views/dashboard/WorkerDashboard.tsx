// Worker dashboard (#306): every worker this dispatcher runs, here and on worker machines, as a
// live tile. Arrow keys move between the tiles, Enter or a click opens the worker's full terminal
// (a click into it types to the agent, #944), Esc outside the terminal goes back to the grid and to the tile that was open. Issues
// labelled "in progress" that nobody works on are no workers: the orphan list below lists them
// (#337).

import {
  Fragment,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { dispatcherWorkers } from "../../core/api";
import type { DispatcherWorkers, RepoModel } from "../../core/types";
import { holdWorkers, type HeldWorkers } from "./terminal";
import { t, tp } from "../../i18n";
import { AgentIcon } from "../../ui/AgentIcon";
import { EmptyState } from "../../ui/EmptyState";
import { LoadLineView, useLoadLine } from "../shell/LoadLine";
import { WorkKindMark } from "../../ui/WorkKindMark";
import { TerminalView } from "./TerminalView";
import { tileElapsed, tilePlace, WorkerTile } from "./WorkerTile";
import { focusTag, type FocusTag } from "./releaseFocus";
import {
  dashboardTiles,
  gridColumns,
  gridMove,
  lastZoomedTile,
  parseWorkerKey,
  repoTiles,
  tileMinWidth,
  type WorkerTileModel,
} from "./workerGrid";
import "./WorkerDashboard.css";

/** The tile's tag when its issue lies outside the repository's release focus. */
function tileFocusTag(tile: WorkerTileModel, repos: readonly RepoModel[]): FocusTag | null {
  const key = parseWorkerKey(tile.key);
  if (key === null || tile.kind !== "worker") return null;
  const repo = repos.find((r) => r.account_id === key.account && r.full_name === key.repo);
  return focusTag(repo, key.number);
}

/** The person's own sessions (#991): they lead the same grid as the workers. */
export interface OwnGrid {
  /**
   * `id` is the `data-grid-key` of the tile's main button; `tabbable` makes it the grid's one tab
   * stop.
   */
  readonly tiles: readonly {
    readonly id: string;
    readonly render: (tabbable: boolean) => ReactNode;
  }[];
  /** Their errors, notices and dialogs; shown with the grid. */
  readonly extra: ReactNode;
}

/** The grid key of a focused element, `null` for anything else in the grid. */
function gridKeyOf(node: EventTarget): string | null {
  return node instanceof HTMLElement ? (node.dataset["gridKey"] ?? null) : null;
}

function gridButton(grid: HTMLElement | null, key: string): HTMLElement | null {
  return grid?.querySelector<HTMLElement>(`[data-grid-key="${CSS.escape(key)}"]`) ?? null;
}

/** How often the worker list is read while the dashboard shows. */
const POLL_MS = 3000;

/**
 * Scrolls only the pane that holds the zoom (the app shell around it stays put; `scrollIntoView`
 * would also move the window's own layout) so the zoom's top goes to the pane's top. Where the
 * whole page fits, the terminal sizes itself so nothing is left to scroll (#944).
 */
function scrollZoomIntoView(zoom: HTMLElement): void {
  const pane = scrollPane(zoom);
  if (pane !== null)
    pane.scrollTop += zoom.getBoundingClientRect().top - pane.getBoundingClientRect().top;
}

/** The nearest ancestor of `node` that scrolls vertically; `null` when none does. */
function scrollPane(node: HTMLElement): HTMLElement | null {
  for (let pane = node.parentElement; pane !== null; pane = pane.parentElement) {
    const { overflowY } = getComputedStyle(pane);
    if ((overflowY === "auto" || overflowY === "scroll") && pane.scrollHeight > pane.clientHeight) {
      return pane;
    }
  }
  return null;
}

type ListState =
  | { readonly kind: "loading" }
  | { readonly kind: "failed" }
  | { readonly kind: "ready"; readonly held: HeldWorkers };

/** The list after a poll (`null`: the poll failed), see {@link holdWorkers}. */
function nextList(current: ListState, reply: DispatcherWorkers | null, now: number): ListState {
  const held = holdWorkers(current.kind === "ready" ? current.held : null, reply, now);
  if (held !== null) return { kind: "ready", held };
  // Before the first answer a failure says so instead of loading forever.
  return { kind: "failed" };
}

export function WorkerDashboard({
  repos,
  now,
  actions,
  scope,
  onZoom,
  openKey = null,
  onOpened,
  resetRequest = 0,
  loading = false,
  own,
}: {
  readonly repos: readonly RepoModel[];
  readonly now: number;
  /** Park/stop controls for the zoomed worker. */
  readonly actions?: ((tile: WorkerTileModel) => ReactNode) | undefined;
  /**
   * Only the sessions of this repository (#879): the repo view's tiles. Its empty state is one
   * calm line, since the queue beside it says what comes next.
   */
  readonly scope?: { readonly account: string; readonly repo: string } | undefined;
  /**
   * Told the issue key of the tile opened large, `null` once it closes again, so the page can give
   * it the room.
   */
  readonly onZoom?: ((zoomed: string | null) => void) | undefined;
  /**
   * A session to open large (its issue key) as soon as the list is known, the same as Enter on its
   * tile; `onOpened` says whether a running worker had it.
   */
  readonly openKey?: string | null | undefined;
  readonly onOpened?: ((found: boolean) => void) | undefined;
  /** Changes when the user opens this page again from the navigation: the zoom closes (#947). */
  readonly resetRequest?: number | undefined;
  /** The read model the tiles join with has not answered yet (#1421). */
  readonly loading?: boolean | undefined;
  readonly own?: OwnGrid | undefined;
}) {
  const [list, setList] = useState<ListState>({ kind: "loading" });
  const [zoomed, setZoomed] = useState<string | null>(null);
  const [resetSeen, setResetSeen] = useState(resetRequest);
  if (resetSeen !== resetRequest) {
    setResetSeen(resetRequest);
    setZoomed(null);
  }
  const [focus, setFocus] = useState<string | null>(null);
  const grid = useRef<HTMLUListElement>(null);
  const returnTo = useRef<string | null>(null);
  const zoomBox = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = () => {
      dispatcherWorkers().then(
        (reply) => {
          if (!live) return;
          const now = Date.now();
          setList((current) => nextList(current, reply, now));
          if (reply.state !== "unsupported") timer = setTimeout(poll, POLL_MS);
        },
        () => {
          if (!live) return;
          // Later failures keep the last list on screen (a dispatcher being updated, #965).
          const now = Date.now();
          setList((current) => nextList(current, null, now));
          timer = setTimeout(poll, POLL_MS);
        },
      );
    };
    poll();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, []);

  const reply = list.kind === "ready" ? list.held.reply : null;
  const phase = list.kind === "ready" ? list.held.phase : "live";
  const all = reply === null ? [] : dashboardTiles(reply.workers, repos);
  const tiles = scope === undefined ? all : repoTiles(all, scope.account, scope.repo);
  // Until the worker list and every repository answered, "no sessions" is not known (#1421).
  const line = useLoadLine(loading || list.kind === "loading");
  // One order over both groups: the own sessions first, then the workers.
  const ownTiles = own?.tiles ?? [];
  const order = [...ownTiles.map((tile) => tile.id), ...tiles.map((tile) => tile.key)];
  const focused = focus !== null && order.includes(focus) ? focus : order[0];

  // A session asked for from outside opens large once the list is known; a request for one no
  // worker runs is answered as not found.
  const [openSeen, setOpenSeen] = useState<{ key: string; found: boolean } | null>(null);
  if (openKey === null && openSeen !== null) setOpenSeen(null);
  if (openKey !== null && openSeen?.key !== openKey && list.kind !== "loading") {
    const found = tiles.some((tile) => tile.key === openKey);
    setOpenSeen({ key: openKey, found });
    if (found) setZoomed(openKey);
  }
  useEffect(() => {
    if (openSeen !== null && openSeen.key === openKey) onOpened?.(openSeen.found);
  }, [openSeen, openKey, onOpened]);

  useEffect(() => {
    onZoom?.(zoomed);
  }, [zoomed, onZoom]);

  // Gone while zoomed (one of the own sessions opened large): the page no longer shows this one.
  useEffect(
    () => () => {
      onZoom?.(null);
    },
    [onZoom],
  );

  // Back from the zoom: the tile that was open gets the focus again.
  useEffect(() => {
    if (zoomed !== null || returnTo.current === null) return;
    gridButton(grid.current, returnTo.current)?.focus();
    returnTo.current = null;
  }, [zoomed]);

  // Into the zoom: the terminal moves to the top of the scrolling panel, so in the narrow window
  // it shows without scrolling instead of starting below the board's header.
  useEffect(() => {
    if (zoomed === null || zoomBox.current === null) return;
    const box = zoomBox.current;
    scrollZoomIntoView(box);
    // The opened tile is gone: the focus goes into the terminal, so keys reach the agent at once
    // (Shift-Esc leaves it for the way back at the top of the zoom).
    box
      .querySelector<HTMLElement>('[data-testid="terminal-screen"]')
      ?.focus({ preventScroll: true });
  }, [zoomed]);

  const open = zoomed === null ? null : (tiles.find((tile) => tile.key === zoomed) ?? null);
  // A session that ended while zoomed keeps its heading and title (#915): the dispatcher no
  // longer lists it, but the view still shows its last screen.
  const [lastOpen, setLastOpen] = useState<WorkerTileModel | null>(null);
  const latest = lastZoomedTile(lastOpen, open);
  if (latest !== lastOpen) setLastOpen(latest);
  const shown = open ?? (lastOpen?.key === zoomed ? lastOpen : null);
  if (zoomed !== null) {
    const openElapsed = open === null ? null : tileElapsed(open, now);
    const meta =
      open === null ? null : (
        <p className="wdash__zoom-meta" data-testid="workers-zoom-meta">
          <WorkKindMark kind={open.kind} />
          <AgentIcon agent={open.agent} />
          {[
            tilePlace(open.host),
            openElapsed === null ? null : t("workers.elapsed", { time: openElapsed }),
          ]
            .filter((part) => part !== null)
            .join(" · ")}
        </p>
      );
    const parsedLabel = shown?.label ?? zoomed;
    return (
      <div ref={zoomBox} className="wdash wdash--zoom" data-testid="workers-zoom">
        <TerminalView
          // A restart that replaced the process (an exit without a pull request) gets a fresh
          // view of the new one; a restart in place is followed by the stream itself.
          key={`${zoomed}:${String(shown?.restarts ?? 0)}`}
          issueKey={zoomed}
          listed={open !== null}
          label={parsedLabel}
          title={shown?.title ?? ""}
          modelChoice={shown?.modelChoice}
          agent={shown?.agent}
          meta={meta}
          actions={open === null || actions === undefined ? undefined : actions(open)}
          backLabel={t(scope === undefined ? "workers.back" : "workers.backSessions")}
          fill
          autoFocus
          onClose={() => {
            returnTo.current = zoomed;
            setZoomed(null);
          }}
        />
      </div>
    );
  }

  // Arrow keys and focus of every tile, own and worker alike, handled on the grid.
  const onKeyDown = (event: KeyboardEvent<HTMLUListElement>) => {
    const index = order.indexOf(gridKeyOf(event.target) ?? "");
    if (index < 0 || grid.current === null) return;
    const style = getComputedStyle(grid.current);
    const columns = gridColumns(style.gridTemplateColumns);
    const next = gridMove(index, event.key, columns, order.length, style.direction === "rtl");
    if (next === null) return;
    event.preventDefault();
    const target = order[next];
    if (target === undefined) return;
    setFocus(target);
    gridButton(grid.current, target)?.focus();
  };

  // What there is to say about the workers when none shows as a tile.
  let status: ReactNode = null;
  if (list.kind === "failed") {
    status = (
      <p className="orch-status" role="alert" data-testid="workers-failed">
        {t("workers.failed")}
      </p>
    );
  } else if (reply === null || (tiles.length === 0 && line !== null)) {
    status = (
      <div className="wdash__loading" data-testid="workers-loading">
        <LoadLineView what="workers" model={line ?? { done: 0, total: null, percent: null }} />
      </div>
    );
  } else if (phase === "lost" && tiles.length === 0) {
    // The dispatcher did not come back after an update or restart: say what to do (#965).
    status = (
      <p className="orch-status" role="alert" data-testid="workers-lost">
        {t("workers.reconnectFailed")}
      </p>
    );
  } else if (tiles.length === 0 && scope !== undefined) {
    status = (
      <p className="wdash__hint" data-testid="workers-empty">
        {reply.state === "running" ? t("workers.repoEmpty") : t("workers.offline")}
      </p>
    );
  } else if (tiles.length === 0) {
    status = (
      <div className="wdash wdash--empty" data-testid="workers-empty">
        <EmptyState>
          {reply.state === "running" ? t("workers.emptyTitle") : t("workers.offline")}
        </EmptyState>
        {reply.state === "running" && <p className="wdash__hint">{t("workers.emptyText")}</p>}
      </div>
    );
  }
  // A failed list shows no worker tiles beside its alert.
  const workers = list.kind === "failed" ? [] : tiles;
  if (order.length === 0 || (ownTiles.length === 0 && workers.length === 0)) {
    return (
      <>
        {own?.extra}
        {status}
      </>
    );
  }

  const count =
    phase === "reconnecting"
      ? tp("workers.reconnecting", workers.length)
      : tp("workers.count", workers.length);
  return (
    <div className="wdash" data-testid="workers">
      {own?.extra}
      {workers.length > 0 && (
        <div className="wdash__bar">
          <p className="wdash__count" role="status" data-testid="workers-count">
            {ownTiles.length > 0 && `${tp("workers.ownCount", ownTiles.length)} · `}
            {count}
          </p>
          <p className="wdash__hint">{t("workers.gridHint")}</p>
        </div>
      )}
      <ul
        ref={grid}
        className="wdash__grid"
        aria-label={t(ownTiles.length > 0 ? "workers.repoSessions" : "workers.gridLabel")}
        // Fewer sessions, larger tiles (#879): the grid always shows them all.
        style={{ "--tile-min": `${String(tileMinWidth(order.length))}px` } as CSSProperties}
        data-count={order.length}
        onKeyDown={onKeyDown}
        onFocus={(event) => {
          const key = gridKeyOf(event.target);
          if (key !== null) setFocus(key);
        }}
      >
        {ownTiles.map((tile) => (
          <Fragment key={tile.id}>{tile.render(tile.id === focused)}</Fragment>
        ))}
        {workers.map((tile) => (
          <WorkerTile
            key={tile.key}
            tile={tile}
            focusTag={tileFocusTag(tile, repos)}
            now={now}
            tabbable={tile.key === focused}
            onOpen={() => {
              setFocus(tile.key);
              setZoomed(tile.key);
            }}
          />
        ))}
      </ul>
      {status}
    </div>
  );
}
