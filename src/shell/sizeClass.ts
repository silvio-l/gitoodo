// Size classes of the app's own width (not the viewport), so the tray panel, the window and a
// narrow browser tab pick the same layout. Pure model plus one observer hook; no markup here.

import { useEffect, useRef, useState, type RefObject } from "react";

/** @public */
export type SizeClass = "compact" | "medium" | "expanded" | "wide";

/** Lower bounds in CSS px; a width equal to the bound belongs to the larger class. */
/** @public */
export const SIZE_BREAKPOINTS = { medium: 560, expanded: 900, wide: 1280 } as const;

/** @public */
export function sizeClassOf(width: number): SizeClass {
  if (width >= SIZE_BREAKPOINTS.wide) return "wide";
  if (width >= SIZE_BREAKPOINTS.expanded) return "expanded";
  if (width >= SIZE_BREAKPOINTS.medium) return "medium";
  return "compact";
}

/** @public */
export interface LayoutDescriptor {
  /** Where the sections live. */
  readonly nav: "tabs" | "rail" | "sidebar";
  /** Rail entries show icon and label. */
  readonly navLabels: boolean;
  /** Two-pane pages (settings) show list and detail together; otherwise one is pushed. */
  readonly sideBySide: boolean;
  /**
   * How the detail sheet opens from the inline-end edge (#478): `cover` takes the whole content
   * area, `partial` about two thirds of the window and leaves part of the list uncovered.
   */
  readonly sheet: "cover" | "partial";
}

/** @public */
export function layoutOf(sizeClass: SizeClass): LayoutDescriptor {
  switch (sizeClass) {
    case "compact":
      return { nav: "tabs", navLabels: true, sideBySide: false, sheet: "cover" };
    case "medium":
      return { nav: "rail", navLabels: true, sideBySide: false, sheet: "cover" };
    case "expanded":
    case "wide":
      return { nav: "sidebar", navLabels: true, sideBySide: true, sheet: "partial" };
  }
}

/**
 * Whether the element is at least `min` px wide, observed like `useSizeClass`: the state changes
 * only when the answer does. `initial` is used until the first measurement.
 * @public
 */
export function useFitsWidth(ref: RefObject<Element | null>, min: number, initial = true): boolean {
  const [fits, setFits] = useState(initial);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const apply = (width: number): void => {
      setFits(width >= min);
    };
    apply(el.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (entry) apply(entry.contentRect.width);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, [ref, min]);
  return fits;
}

/**
 * Observes the element's own width and returns its size class. The state only changes when the
 * class changes, so width changes inside one class cause no re-render. `initial` is used until
 * the first measurement.
 * @public
 */
export function useSizeClass(
  ref: RefObject<Element | null>,
  initial: SizeClass = "compact",
): SizeClass {
  const [sizeClass, setSizeClass] = useState<SizeClass>(initial);
  const last = useRef(initial);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const apply = (width: number): void => {
      const next = sizeClassOf(width);
      if (next !== last.current) {
        last.current = next;
        setSizeClass(next);
      }
    };
    apply(el.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (entry) apply(entry.contentRect.width);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, [ref]);
  return sizeClass;
}
