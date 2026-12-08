import { afterEach, describe, expect, it, vi } from "vitest";

import { headerPopovers } from "./prefs";

type Listener = (event: unknown) => void;

function fakeDetails(): { details: unknown; fire: (type: string, event: unknown) => void } {
  const listeners = new Map<string, Listener[]>();
  const summary = { focus: vi.fn() };
  const details = {
    open: true,
    querySelector: () => summary,
    querySelectorAll: () => [],
    hasAttribute: () => false,
    contains: () => true,
    addEventListener: (type: string, fn: Listener) => {
      listeners.set(type, [...(listeners.get(type) ?? []), fn]);
    },
  };
  return {
    details,
    fire: (type, event) => {
      for (const fn of listeners.get(type) ?? []) fn(event);
    },
  };
}

describe("header popovers", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("closes the mobile menu when a link inside is activated", () => {
    const { details, fire } = fakeDetails();
    class FakeNode {
      readonly marker = true;
    }
    vi.stubGlobal("Element", FakeNode);
    vi.stubGlobal("Node", FakeNode);
    vi.stubGlobal("document", {
      querySelectorAll: () => [details],
      addEventListener: () => undefined,
    });
    headerPopovers();
    const target = new FakeNode();
    Object.assign(target, { closest: () => ({}) });
    fire("click", { target });
    expect((details as { open: boolean }).open).toBe(false);
  });
});
