import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import { t } from "../i18n";
import {
  clampWidth,
  clickWidth,
  dragWidth,
  keyWidth,
  loadPaneWidth,
  PANE_CLICK_SLOP,
  paneBounds,
  savePaneWidth,
  type PaneBounds,
} from "./paneWidth";
import "./PaneSplitter.css";

/** Width of the pane in front of a divider, as the divider and the pane share it. */
export interface PaneWidth {
  /** Effective width in px: the stored or default width within the current bounds. */
  readonly width: number;
  readonly bounds: PaneBounds;
  /** Width the pane follows while nothing is stored, before clamping. */
  readonly defaultWidth: number;
  /** Shows a width; `persist` also stores it for the next start. */
  readonly set: (width: number, persist: boolean) => void;
  /** Forgets the stored width; the pane follows its default again. */
  readonly reset: () => void;
}

/**
 * The resizable width of a pane inside `container` (#491). `restMin` is what the panes behind the
 * divider need at least; the width gives way when the container shrinks and comes back when it
 * grows, the stored value stays as the user left it. `defaultWidth` may depend on the container
 * width (the detail sheet, #478).
 */
export function usePaneWidth({
  id,
  container,
  defaultWidth,
  min,
  restMin,
}: {
  /** Storage id of this divider. */
  readonly id: string;
  readonly container: RefObject<HTMLElement | null>;
  readonly defaultWidth: number | ((available: number) => number);
  readonly min: number;
  readonly restMin: number;
}): PaneWidth {
  const [stored, setStored] = useState(() => loadPaneWidth(id));
  const [available, setAvailable] = useState<number | null>(null);

  useEffect(() => {
    const el = container.current;
    // The observer also reports the first size right after observe().
    if (el === null || typeof ResizeObserver === "undefined") return undefined;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (entry) setAvailable(entry.contentRect.width);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, [container]);

  const fallback = typeof defaultWidth === "number" ? defaultWidth : defaultWidth(available ?? 0);
  const wanted = stored ?? fallback;
  const bounds =
    available === null ? { min, max: Math.max(min, wanted) } : paneBounds(available, min, restMin);
  const width = clampWidth(wanted, bounds);

  const set = useCallback(
    (next: number, persist: boolean) => {
      setStored(next);
      if (persist) savePaneWidth(id, next);
    },
    [id],
  );
  const reset = useCallback(() => {
    setStored(null);
    savePaneWidth(id, null);
  }, [id]);

  return { width, bounds, defaultWidth: fallback, set, reset };
}

function isRtl(el: Element): boolean {
  return getComputedStyle(el).direction === "rtl";
}

/**
 * The vertical divider between two panes (#491): a hairline with a wider grab area. Drag it,
 * click it to step through minimum, default and maximum width without dragging (#1050, WCAG 2.5.7),
 * or focus it and use the arrow keys (Shift for larger steps), Home and End; Enter or a double
 * click returns to the default width. `edge` says where the pane sits whose width it sets: at the
 * inline start (sidebar, list) or the inline end (detail sheet, #478); dragging and the arrow
 * keys follow it, mirrored right to left.
 */
export function PaneSplitter({
  pane,
  label,
  controls,
  testId,
  edge = "start",
}: {
  readonly pane: PaneWidth;
  readonly label: string;
  /** Id of the pane whose width the divider sets. */
  readonly controls: string;
  readonly testId: string;
  readonly edge?: "start" | "end";
}) {
  // A pane at the inline end grows when the pointer moves towards the inline start: the same
  // as a pane at the start in the opposite writing direction.
  const flipped = (el: Element): boolean => isRtl(el) !== (edge === "end");
  const drag = useRef<{
    x: number;
    start: number;
    rtl: boolean;
    last: number;
    /** The pointer left the click slop: from then on this press is a drag. */
    moved: boolean;
  } | null>(null);
  const [dragging, setDragging] = useState(false);
  const { width, bounds, defaultWidth, set, reset } = pane;

  /** `click` is true for a pointer released on the divider, false for a cancelled press. */
  const end = (click: boolean): void => {
    const current = drag.current;
    if (current === null) return;
    drag.current = null;
    setDragging(false);
    document.documentElement.removeAttribute("data-pane-dragging");
    if (current.moved) {
      if (current.last !== current.start) set(current.last, true);
      return;
    }
    if (!click) return;
    const next = clickWidth(current.start, defaultWidth, bounds);
    if (next === "reset") reset();
    else set(next, true);
  };

  // A divider that unmounts mid-drag must not leave the page in the dragging cursor.
  useEffect(
    () => () => {
      document.documentElement.removeAttribute("data-pane-dragging");
    },
    [],
  );

  // A focused divider that leaves with a smaller window (the sheet now covers the list) would
  // drop the focus to the page (#1158): the pane it sized takes it at its heading, if still shown.
  const node = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = node.current;
    return () => {
      if (el === null || document.activeElement !== el) return;
      requestAnimationFrame(() => {
        if (document.activeElement !== null && document.activeElement !== document.body) return;
        document
          .getElementById(controls)
          ?.querySelector<HTMLElement>("h1[tabindex], h2[tabindex], h3[tabindex]")
          ?.focus();
      });
    };
  }, [controls]);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>): void => {
    if (event.button !== 0) return;
    event.preventDefault();
    const el = event.currentTarget;
    el.setPointerCapture(event.pointerId);
    el.focus();
    drag.current = {
      x: event.clientX,
      start: width,
      rtl: flipped(el),
      last: width,
      moved: false,
    };
    setDragging(true);
    document.documentElement.setAttribute("data-pane-dragging", "");
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>): void => {
    const current = drag.current;
    if (current === null) return;
    const dx = event.clientX - current.x;
    if (!current.moved) {
      if (Math.abs(dx) < PANE_CLICK_SLOP) return;
      current.moved = true;
    }
    const next = dragWidth(current.start, event.clientX - current.x, current.rtl, bounds);
    if (next === current.last) return;
    current.last = next;
    set(next, false);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>): void => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const next = keyWidth(event.key, width, bounds, {
      shift: event.shiftKey,
      rtl: flipped(event.currentTarget),
    });
    if (next === null) return;
    event.preventDefault();
    if (next === "reset") reset();
    else set(next, true);
  };

  return (
    <div
      ref={node}
      className="pane-splitter"
      role="separator"
      tabIndex={0}
      aria-orientation="vertical"
      aria-label={label}
      title={`${label}: ${t("shell.resizeHint")}`}
      aria-controls={controls}
      aria-valuenow={width}
      aria-valuemin={bounds.min}
      aria-valuemax={bounds.max}
      data-dragging={dragging ? "" : undefined}
      data-testid={testId}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={() => {
        end(true);
      }}
      onPointerCancel={() => {
        end(false);
      }}
      onLostPointerCapture={() => {
        end(false);
      }}
      onDoubleClick={reset}
      onKeyDown={onKeyDown}
    />
  );
}
