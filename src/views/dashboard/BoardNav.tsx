// Navigation between the board's subpages (#729): a segmented control in the tray panel, a quiet
// top bar from the small window up. A `nav` of page buttons (`aria-current="page"`): choosing one
// shows another page of the board, so focus moves on to that page's heading, as after a link.
// The subpage lives in the router, so other views can open the board on any of its pages and
// Back/Forward (⌘[ / ⌘], the mouse's side buttons) walk the visited ones.

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { t } from "../../i18n";
import { useRouter, type BoardPage } from "../../state/router";
import { isTypingTarget, matchShortcut } from "../../ui/shortcuts";
import { guessMac } from "../help/variant";
import { useShellLayout } from "../shell/layout";
import { BOARD_PAGE_LABEL, BOARD_PAGES, shownBoardPage, type BoardMode } from "./boardPages";
import "./BoardNav.css";
import "./BoardPages.css";

/** Mouse buttons that mean Back and Forward (`MouseEvent.button`). */
const MOUSE_BACK = 3;
const MOUSE_FORWARD = 4;

export interface BoardPageState {
  /** The subpage shown, already checked against the mode. */
  readonly page: BoardPage;
  readonly pages: readonly BoardPage[];
  readonly select: (page: BoardPage) => void;
  /** The subpage heading; it takes the focus after every switch. */
  readonly heading: RefObject<HTMLHeadingElement | null>;
}

/**
 * The board's subpage for `mode`, with the focus move after a switch and the Back/Forward keys
 * and mouse buttons while the board shows.
 */
export function useBoardPage(mode: BoardMode): BoardPageState {
  const { board, showBoard, boardHistory } = useRouter();
  const page = shownBoardPage(board.page, mode);
  const heading = useRef<HTMLHeadingElement>(null);
  const seen = useRef(board.request);

  // Only a switch moves focus; opening the board keeps it where the shell put it.
  useLayoutEffect(() => {
    if (seen.current === board.request) return;
    seen.current = board.request;
    heading.current?.focus();
  }, [board.request]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const id = matchShortcut(event, "board", {
        mac: guessMac,
        typing: isTypingTarget(event.target),
      });
      if (id === null) return;
      event.preventDefault();
      boardHistory(id === "board.back" ? "back" : "forward");
    };
    const onMouse = (event: MouseEvent) => {
      if (event.button !== MOUSE_BACK && event.button !== MOUSE_FORWARD) return;
      event.preventDefault();
      boardHistory(event.button === MOUSE_BACK ? "back" : "forward");
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mouseup", onMouse);
    };
  }, [boardHistory]);

  return { page, pages: BOARD_PAGES[mode], select: showBoard, heading };
}

export function BoardNav({
  state,
  counts = {},
}: {
  readonly state: BoardPageState;
  /** A quiet number beside a page label (e.g. running agents); magenta never, it is no wait. */
  readonly counts?: Partial<Record<BoardPage, number>>;
}) {
  const { sizeClass } = useShellLayout();
  const compact = sizeClass === "compact";
  const list = useRef<HTMLUListElement>(null);
  const edges = useScrollEdges(list, compact);

  // A row that scrolls sideways (the tray's switch #1059, the top bar #1062) keeps the current
  // page in view; only the row scrolls, never the page around it.
  useLayoutEffect(() => {
    const bar = list.current;
    const current = bar?.querySelector<HTMLElement>('[aria-current="page"]');
    if (!bar || !current || bar.scrollWidth <= bar.clientWidth) return;
    const box = bar.getBoundingClientRect();
    const item = current.getBoundingClientRect();
    if (item.left < box.left) bar.scrollLeft -= box.left - item.left;
    else if (item.right > box.right) bar.scrollLeft += item.right - box.right;
  }, [state.page, compact]);

  return (
    <nav
      className={compact ? "board-nav board-nav--segmented" : "board-nav board-nav--bar"}
      aria-label={t("board.pagesLabel")}
      data-testid="dashboard-pages"
    >
      <ul
        ref={list}
        className="board-nav__list"
        data-more-start={edges.start ? "" : undefined}
        data-more-end={edges.end ? "" : undefined}
      >
        {state.pages.map((page) => {
          const current = page === state.page;
          const count = counts[page];
          return (
            <li key={page} className="board-nav__item">
              <button
                type="button"
                className="board-nav__page"
                aria-current={current ? "page" : undefined}
                data-testid={`dashboard-page-${page}`}
                onClick={() => {
                  state.select(page);
                }}
              >
                <span className="board-nav__label">{t(BOARD_PAGE_LABEL[page])}</span>
                {count !== undefined && count > 0 && (
                  <span className="board-nav__count">{count}</span>
                )}
              </button>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}

/**
 * Whether the row hides pages before or after the visible part (in reading direction), so the
 * segmented control can fade that edge; only measured while `active`.
 */
function useScrollEdges(
  ref: RefObject<HTMLElement | null>,
  active: boolean,
): { readonly start: boolean; readonly end: boolean } {
  const [edges, setEdges] = useState({ start: false, end: false });
  useLayoutEffect(() => {
    const element = ref.current;
    if (!active || element === null) {
      setEdges({ start: false, end: false });
      return;
    }
    const measure = () => {
      // In right-to-left rows `scrollLeft` runs from 0 to negative values.
      const offset = Math.abs(element.scrollLeft);
      const hidden = element.scrollWidth - element.clientWidth;
      const start = offset > 1;
      const end = hidden - offset > 1;
      setEdges((old) => (old.start === start && old.end === end ? old : { start, end }));
    };
    measure();
    element.addEventListener("scroll", measure, { passive: true });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(element);
    return () => {
      element.removeEventListener("scroll", measure);
      observer?.disconnect();
    };
  }, [ref, active]);
  return edges;
}
