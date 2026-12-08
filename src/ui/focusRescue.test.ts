import { describe, expect, it } from "vitest";
import { focusLost, landingOf, PAGE_HEADING } from "./focusRescue";

describe("focusLost", () => {
  const body = {} as Element;
  it("reads focus on the page or nowhere as lost", () => {
    expect(focusLost(null, body)).toBe(true);
    expect(focusLost(body, body)).toBe(true);
  });
  it("leaves focus on a control alone", () => {
    expect(focusLost({} as Element, body)).toBe(false);
  });
});

/** A stand-in element: laid out or not, inside an inert part or not. */
function fake(shown: boolean, inert = false): HTMLElement {
  return {
    getClientRects: () => ({ length: shown ? 1 : 0 }),
    closest: () => (inert ? ({} as Element) : null),
  } as unknown as HTMLElement;
}

function container(headings: HTMLElement[], controls: HTMLElement[]): Element {
  return {
    querySelectorAll: (selector: string) =>
      selector === `[${PAGE_HEADING}]` ? headings : controls,
  } as unknown as Element;
}

describe("landingOf", () => {
  it("lands on the shown page's heading before its first control (#1136)", () => {
    const heading = fake(true);
    const control = fake(true);
    expect(landingOf(container([heading], [control]))).toBe(heading);
  });
  it("skips a heading that is not laid out or inert", () => {
    const control = fake(true);
    expect(landingOf(container([fake(false), fake(true, true)], [control]))).toBe(control);
  });
  it("finds nothing without a container", () => {
    expect(landingOf(null)).toBeNull();
  });
});
