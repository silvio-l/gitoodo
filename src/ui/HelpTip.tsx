// A question mark beside a figure that needs explaining (#1847): its explanation shows at once on
// hover and on keyboard focus, a click or tap keeps it open (and closes it again), Escape and a
// click elsewhere close it. The text is the button's description (`aria-describedby`), so a
// screen reader reads it with the button whether it shows or not. The bubble goes to the end of
// the page (a portal) with a fixed position beside the icon, so no clipping strip or tile around
// the icon cuts it off; it stays open while the pointer moves onto it (WCAG 1.4.13). The button is
// an interactive element of its own: never put it inside another button or link.

import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useReducer,
  useRef,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { createPortal } from "react-dom";

import { t } from "../i18n";
import { Icon } from "./Icon";
import "./HelpTip.css";

/** What happens to a help tip. */
export type HelpTipEvent = "enter" | "leave" | "focus" | "blur" | "toggle" | "escape" | "outside";

export interface HelpTipState {
  /** The mouse is over the icon or the bubble. */
  readonly hover: boolean;
  /** The icon has keyboard focus. */
  readonly focus: boolean;
  /** A click or tap keeps it open until the next one, Escape or a click elsewhere. */
  readonly pinned: boolean;
  /** Escape or a second click closed it; the next hover or focus opens it again. */
  readonly dismissed: boolean;
}

export const HELP_TIP_CLOSED: HelpTipState = {
  hover: false,
  focus: false,
  pinned: false,
  dismissed: false,
};

/** Whether the bubble shows. */
export function helpTipOpen(s: HelpTipState): boolean {
  return !s.dismissed && (s.hover || s.focus || s.pinned);
}

/** The next state of a help tip after `event`. */
export function helpTipNext(s: HelpTipState, event: HelpTipEvent): HelpTipState {
  switch (event) {
    case "enter":
      return s.hover ? s : { ...s, hover: true, dismissed: false };
    case "leave":
      return { ...s, hover: false };
    case "focus":
      return { ...s, focus: true, dismissed: false };
    case "blur":
      return { ...s, focus: false, pinned: false };
    case "toggle":
      // Open by hover or focus (or closed), a click keeps it open; kept, a click closes it.
      return s.pinned
        ? { ...s, pinned: false, dismissed: true }
        : { ...s, pinned: true, dismissed: false };
    case "escape":
      return { ...s, pinned: false, dismissed: true };
    case "outside":
      return { ...s, pinned: false };
  }
}

/** How long the pointer may be off icon and bubble before it closes: the way between the two. */
const LEAVE_MS = 150;
/** Space between the icon and the bubble, and the least space to the window's edge. */
const GAP = 6;
const EDGE = 8;

/**
 * Where the bubble goes: below the icon (above it when the window ends first), starting at the
 * icon's start edge in the reading direction and kept inside the window.
 */
export function bubblePlace(
  anchor: { left: number; right: number; top: number; bottom: number },
  bubble: { width: number; height: number },
  view: { width: number; height: number },
  rtl: boolean,
): { left: number; top: number } {
  const start = rtl ? anchor.right + EDGE - bubble.width : anchor.left - EDGE;
  const left = Math.max(EDGE, Math.min(start, view.width - EDGE - bubble.width));
  const below = anchor.bottom + GAP;
  const top =
    below + bubble.height > view.height - EDGE && anchor.top - GAP - bubble.height >= EDGE
      ? anchor.top - GAP - bubble.height
      : below;
  return { left, top };
}

export interface HelpTipProps {
  /** The explanation. */
  readonly text: string;
  /** The figure it explains, for the button's name ("What does "Quota lasts" mean?"). */
  readonly label: string;
  readonly testId?: string;
}

export function HelpTip({ text, label, testId }: HelpTipProps) {
  const id = useId();
  const [state, dispatch] = useReducer(helpTipNext, HELP_TIP_CLOSED);
  const open = helpTipOpen(state);
  const button = useRef<HTMLButtonElement>(null);
  const bubble = useRef<HTMLSpanElement>(null);
  const leaveTimer = useRef<number | undefined>(undefined);
  useEffect(
    () => () => {
      window.clearTimeout(leaveTimer.current);
    },
    [],
  );

  const enter = useCallback((e: ReactPointerEvent) => {
    // Touch opens by its tap (the click); a touch's pointer events would open and close at once.
    if (e.pointerType !== "mouse") return;
    window.clearTimeout(leaveTimer.current);
    dispatch("enter");
  }, []);
  const leave = useCallback((e: ReactPointerEvent) => {
    if (e.pointerType !== "mouse") return;
    window.clearTimeout(leaveTimer.current);
    leaveTimer.current = window.setTimeout(() => {
      dispatch("leave");
    }, LEAVE_MS);
  }, []);

  // Placed straight on the element before the page paints, so it never shows at a wrong place.
  const measure = useCallback(() => {
    const a = button.current?.getBoundingClientRect();
    const tip = bubble.current;
    if (a === undefined || tip === null) return;
    // Measured from the corner, so a place near the edge never narrows the next measurement.
    tip.style.left = "0px";
    tip.style.top = "0px";
    const b = tip.getBoundingClientRect();
    const at = bubblePlace(
      a,
      b,
      { width: window.innerWidth, height: window.innerHeight },
      document.documentElement.dir === "rtl",
    );
    tip.style.left = `${String(at.left)}px`;
    tip.style.top = `${String(at.top)}px`;
  }, []);

  useLayoutEffect(() => {
    if (open) measure();
  }, [open, measure, text]);

  // While open: Escape closes (and goes no further), a press elsewhere lets go of a kept bubble,
  // scrolling and resizing move it along.
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      dispatch("escape");
    };
    const onPointer = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (button.current?.contains(target) === true || bubble.current?.contains(target) === true)
        return;
      dispatch("outside");
    };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("scroll", measure, true);
    window.addEventListener("resize", measure);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("scroll", measure, true);
      window.removeEventListener("resize", measure);
    };
  }, [open, measure]);

  const tip = (
    <span
      ref={bubble}
      id={`${id}-tip`}
      role="tooltip"
      className="help-tip__bubble"
      hidden={!open}
      onPointerEnter={enter}
      onPointerLeave={leave}
      data-testid={testId === undefined ? undefined : `${testId}-tip`}
    >
      {text}
    </span>
  );

  return (
    <span className="help-tip">
      <button
        ref={button}
        type="button"
        className="help-tip__button"
        aria-label={t("kpi.helpLabel", { label })}
        aria-describedby={`${id}-tip`}
        data-open={open ? "" : undefined}
        onPointerEnter={enter}
        onPointerLeave={leave}
        onFocus={() => {
          dispatch("focus");
        }}
        onBlur={() => {
          dispatch("blur");
        }}
        onClick={(e) => {
          // The tile around it never takes the click as its own.
          e.stopPropagation();
          dispatch("toggle");
        }}
        data-testid={testId}
      >
        <Icon name="help" />
      </button>
      {/* The end of the page exists only in a browser (not when rendered to a string). */}
      {typeof document !== "undefined" && createPortal(tip, document.body)}
    </span>
  );
}
