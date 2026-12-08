// A tooltip that repeats a visible label only helps while the label is cut off; otherwise it just
// covers the row below.

/** Whether a one-line label is cut off: its text is wider than the box that shows it. */
export function isTruncated(box: { readonly scrollWidth: number; readonly clientWidth: number }) {
  return box.scrollWidth > box.clientWidth;
}

/** The tooltip for `label`: the full text while it is cut off, none while it shows in full. */
export function titleWhenTruncated(label: Element | null, full: string): string {
  return label !== null && isTruncated(label) ? full : "";
}
