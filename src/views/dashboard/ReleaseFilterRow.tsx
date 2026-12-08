// The parts of the release view's filter row that keep it on one line: a select-like button that
// opens a small popover (the repo filter and "Filter (n)"), and the measuring that decides how many
// filters go into "Filter (n)" (./releaseToolbar.ts).

import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";
import {
  collapsedCount,
  COLLAPSE_ORDER,
  resetFocusTarget,
  type ToolbarFilter,
  type ToolbarSpace,
} from "./releaseToolbar";

/** The row's parts the fit reads: the row, the search, the filters' group and the count. */
export interface ToolbarRefs {
  readonly row: RefObject<HTMLDivElement | null>;
  readonly search: RefObject<HTMLElement | null>;
  readonly group: RefObject<HTMLElement | null>;
  readonly found: RefObject<HTMLElement | null>;
}

const px = (value: string): number => {
  const n = Number.parseFloat(value);
  return Number.isFinite(n) ? n : 0;
};

const width = (el: Element | null | undefined): number =>
  el instanceof HTMLElement ? el.getBoundingClientRect().width : 0;

/** The width `el` wants: the count shortens with an ellipsis, so its shown width can be less. */
const natural = (el: HTMLElement | null): number =>
  el === null ? 0 : Math.max(width(el), Math.ceil(el.scrollWidth));

/**
 * How many filters go into "Filter (n)" so the row stays one line. Each filter in the row carries
 * `data-fit="<filter>"`, the reset link `data-fit="reset"`, and a hidden copy of "Filter (n)" with
 * the largest count it can show `data-fit="more"`. A filter or the reset link in the overflow keeps
 * its last width in the row, so no width depends on how many are in it and the fit settles.
 * `filtered`: "Reset filters" is shown.
 */
export function useToolbarFit(refs: ToolbarRefs, filtered: boolean): number {
  const [collapsed, setCollapsed] = useState(0);
  const widths = useRef<Record<ToolbarFilter, number>>({
    type: 0,
    priority: 0,
    release: 0,
    state: 0,
    repo: 0,
    sort: 0,
  });
  const more = useRef(0);
  const reset = useRef(0);

  const { row: rowRef, search: searchRef, group: groupRef, found: foundRef } = refs;
  const fit = useCallback(() => {
    const row = rowRef.current;
    const group = groupRef.current;
    const search = searchRef.current;
    if (row === null || group === null || search === null) return;
    for (const el of group.querySelectorAll<HTMLElement>("[data-fit]")) {
      const id = el.dataset["fit"];
      if (id === "more") more.current = width(el);
      else if (id === "reset") reset.current = width(el);
      else if (id !== undefined && id in widths.current) {
        widths.current[id as ToolbarFilter] = width(el);
      }
    }
    const rowStyle = getComputedStyle(row);
    const rowGap = px(rowStyle.columnGap);
    const inner = row.clientWidth - px(rowStyle.paddingInlineStart) - px(rowStyle.paddingInlineEnd);
    const s: ToolbarSpace = {
      space:
        inner -
        px(getComputedStyle(search).minWidth) -
        natural(foundRef.current) -
        rowGap * (foundRef.current?.textContent ? 2 : 1),
      widths: widths.current,
      more: more.current,
      reset: filtered ? reset.current : 0,
      gap: px(getComputedStyle(group).columnGap),
    };
    setCollapsed(collapsedCount(s));
  }, [rowRef, searchRef, groupRef, foundRef, filtered]);

  // After every render: a value changed a filter's width, or "Filter (n)" took some.
  useLayoutEffect(() => {
    fit();
  });

  useEffect(() => {
    const row = rowRef.current;
    if (row === null || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(fit);
    observer.observe(row);
    if (groupRef.current !== null) observer.observe(groupRef.current);
    if (foundRef.current !== null) observer.observe(foundRef.current);
    // Late fonts change every width without resizing the row.
    void document.fonts.ready.then(fit);
    return () => {
      observer.disconnect();
    };
  }, [fit, rowRef, groupRef, foundRef]);

  return Math.min(collapsed, COLLAPSE_ORDER.length);
}

/**
 * A select-like button with a small popover: Escape and a press outside close it, as does the
 * focus moving on; opening it moves the focus to its first control.
 */
export function ToolbarPopover({
  testId,
  label,
  title,
  text,
  active,
  wide = false,
  fit,
  align,
  children,
}: {
  readonly testId: string;
  /** Read before the shown text ("Repository: All repos"); the shown text stays in the name. */
  readonly label?: string;
  readonly title: string;
  readonly text: string;
  readonly active: boolean;
  /** Room for a searchable list (the repo filter). */
  readonly wide?: boolean;
  /** The `data-fit` name the row measures. */
  readonly fit?: string;
  /** Where the popover hangs: under the button, or at the row's end ("Filter (n)"). */
  readonly align: "button" | "row";
  readonly children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const [shift, setShift] = useState(0);
  const wrap = useRef<HTMLSpanElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const panelId = useId();

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) toggle.current?.focus();
  };

  // Opening moves the focus to the first control; a popover under the button stays in the row.
  useLayoutEffect(() => {
    if (!open) return;
    const box = panel.current;
    const own = wrap.current;
    const row = own?.closest(".release-batch__search-row");
    if (align === "button" && box && own && row) {
      const rtl = getComputedStyle(own).direction === "rtl";
      const b = own.getBoundingClientRect();
      const r = row.getBoundingClientRect();
      const w = box.getBoundingClientRect().width;
      const over = rtl ? r.left - (b.right - w) : b.left + w - r.right;
      setShift(over > 0 ? over : 0);
    }
    // The repo filter's search field, not the remove button of its first chip.
    const first =
      box?.querySelector<HTMLElement>("input") ?? box?.querySelector<HTMLElement>("select, button");
    (align === "button"
      ? first
      : box?.querySelector<HTMLElement>("input, select, button")
    )?.focus();
  }, [open, align]);

  useEffect(() => {
    if (!open) return;
    const onDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node) || wrap.current?.contains(event.target) !== true) {
        setOpen(false);
      }
    };
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("pointerdown", onDown);
    };
  }, [open]);

  const style: CSSProperties | undefined =
    align === "button" && shift > 0 ? { insetInlineStart: -shift } : undefined;

  return (
    <span
      ref={wrap}
      className={`release-batch__pop release-batch__pop--${align}`}
      data-fit={fit}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || !open) return;
        event.preventDefault();
        event.stopPropagation();
        close(true);
      }}
      onBlur={(event) => {
        const next = event.relatedTarget;
        if (open && next instanceof Node && wrap.current?.contains(next) !== true) close(false);
      }}
    >
      <button
        ref={toggle}
        type="button"
        className={`input release-batch__toggle${active ? " release-batch__toggle--active" : ""}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        title={title}
        onClick={() => {
          if (open) close(false);
          else setOpen(true);
        }}
        data-testid={testId}
      >
        {label !== undefined && <span className="visually-hidden">{`${label}: `}</span>}
        <span className="release-batch__toggle-text">{text}</span>
      </button>
      {open && (
        <div
          ref={panel}
          id={panelId}
          className={`release-batch__popover${wide ? " release-batch__popover--wide" : ""}`}
          role="dialog"
          aria-label={label ?? title}
          style={style}
          data-testid={`${testId}-popover`}
        >
          {children}
        </div>
      )}
    </span>
  );
}

/**
 * Keeps the focus in the row after "Reset filters" in "Filter (n)" removed the focused link: the
 * popover's first control, else its button, else the first filter, else the search. The fit may
 * still move filters back into the row on the next render or two, so `afterReset` checks again
 * after each render until two frames have passed, and only where the focus was lost.
 */
export function useResetFocus(row: RefObject<HTMLDivElement | null>): () => void {
  const pending = useRef(false);

  useLayoutEffect(() => {
    if (pending.current) placeAfterReset(row.current);
  });

  return () => {
    pending.current = true;
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        placeAfterReset(row.current);
        pending.current = false;
      });
    });
  };
}

/** Moves the focus to `resetFocusTarget` in `row`, only where it left the row. */
function placeAfterReset(row: HTMLElement | null): void {
  if (row === null) return;
  const active = document.activeElement;
  if (active !== null && active !== document.body && row.contains(active)) return;
  const control = "select, input, button";
  const target = resetFocusTarget<HTMLElement>({
    panel:
      row.querySelector('[data-testid="release-filter-more-popover"]')?.querySelector(control) ??
      null,
    more: row.querySelector('[data-testid="release-filter-more"]'),
    filter: row.querySelector(`.release-batch__filters :is(${control})`),
    search: row.querySelector('[data-testid="release-search"]'),
  });
  target?.focus();
}
