// Settings replace a pushed page (the repository list in compact and medium windows), which is
// drawn anew when they close: the control they were opened from is gone, its successor carries
// the same test ID (#1598).

/** The selector for the element with this test ID, quotes and backslashes escaped. */
export function testIdSelector(id: string): string {
  return `[data-testid="${id.replace(/["\\]/g, "\\$&")}"]`;
}

/** The control in `root` that stands for `gone`, found by its test ID, or null. */
export function sameControl(gone: HTMLElement, root: ParentNode): HTMLElement | null {
  const id = gone.dataset["testid"];
  if (id === undefined || id === "") return null;
  return root.querySelector<HTMLElement>(testIdSelector(id));
}
