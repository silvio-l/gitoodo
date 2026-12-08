import { describe, expect, it } from "vitest";
import {
  BACKDROP_PASS,
  PRESS_WINDOW_MS,
  passBackdropClick,
  pickOpener,
  showModalWithOpener,
  pageWrapTarget,
  wrapTarget,
} from "./modalDialog";

/** Records the order of calls; focus() only takes effect while no modal is open (inert page). */
function fixture(connected = true) {
  const log: string[] = [];
  let modalOpen = false;
  const node = {
    get open() {
      return modalOpen;
    },
    showModal: () => {
      modalOpen = true;
      log.push("showModal");
    },
    close: () => {
      modalOpen = false;
      log.push("close");
    },
  };
  const opener = {
    isConnected: connected,
    focus: () => {
      log.push(modalOpen ? "focus-ignored" : "focus");
    },
  };
  return { log, node, opener };
}

describe("showModalWithOpener", () => {
  it("focuses the opener only after the dialog has closed", () => {
    const { log, node, opener } = fixture();
    const close = showModalWithOpener(node, opener);
    close();
    expect(log).toEqual(["showModal", "close", "focus"]);
  });

  it("does not focus an opener that left the document", () => {
    const { log, node, opener } = fixture(false);
    showModalWithOpener(node, opener)();
    expect(log).toEqual(["showModal", "close"]);
  });

  it("does not open a dialog twice and works without an opener", () => {
    const { log, node } = fixture();
    node.showModal();
    showModalWithOpener(node, null)();
    expect(log).toEqual(["showModal", "close"]);
  });
});

describe("wrapTarget (#337)", () => {
  const list = ["first", "middle", "last"];

  it("wraps Tab from the last control to the first and Shift+Tab back", () => {
    expect(wrapTarget(list, "last", false)).toBe("first");
    expect(wrapTarget(list, "first", true)).toBe("last");
  });

  it("leaves moves inside the list to the browser", () => {
    expect(wrapTarget(list, "middle", false)).toBeNull();
    expect(wrapTarget(list, "first", false)).toBeNull();
    expect(wrapTarget(list, "last", true)).toBeNull();
    expect(wrapTarget([], "first", false)).toBeNull();
  });
});

describe("pickOpener", () => {
  const body = "body";
  it("keeps the focused element", () => {
    expect(pickOpener("button", body, { element: "other", at: 0 }, 10)).toBe("button");
  });
  it("takes the control just pressed when focus is on the page (WebKit click)", () => {
    expect(pickOpener(body, body, { element: "status", at: 100 }, 100 + PRESS_WINDOW_MS)).toBe(
      "status",
    );
    expect(pickOpener(null, body, { element: "status", at: 100 }, 400)).toBe("status");
  });
  it("ignores an old press", () => {
    expect(pickOpener(body, body, { element: "status", at: 0 }, PRESS_WINDOW_MS + 1)).toBeNull();
    expect(pickOpener(body, body, null, 5)).toBeNull();
  });
});

describe("passBackdropClick: a click beside a sheet goes on to the sidebar line under it", () => {
  function dialog() {
    const log: string[] = [];
    let open = true;
    const node = {
      get open() {
        return open;
      },
      showModal: () => {
        open = true;
      },
      close: () => {
        open = false;
        log.push("close");
      },
    };
    return { node, log };
  }

  it("closes the dialog before it looks under the pointer, then returns the line", () => {
    const { node, log } = dialog();
    const line = { id: "line" };
    const through = passBackdropClick(node, () => {
      // While the dialog is open, only its backdrop is under the pointer.
      log.push(node.open ? "pick while open" : "pick");
      return { closest: (selector: string) => (selector === BACKDROP_PASS ? line : null) };
    });
    expect(log).toEqual(["close", "pick"]);
    expect(through).toBe(line);
  });

  it("returns nothing for a click beside anything but a line", () => {
    const { node } = dialog();
    expect(passBackdropClick(node, () => ({ closest: () => null }))).toBeNull();
    expect(passBackdropClick(node, () => null)).toBeNull();
  });
});

describe("pageWrapTarget (#1163)", () => {
  const list = ["first", "middle", "last"];

  it("goes round the page at both ends", () => {
    expect(pageWrapTarget(list, "last", false, false)).toBe("first");
    expect(pageWrapTarget(list, "first", true, false)).toBe("last");
  });

  it("leaves Tab inside the page to the browser", () => {
    expect(pageWrapTarget(list, "middle", false, false)).toBeNull();
    expect(pageWrapTarget(list, "first", false, false)).toBeNull();
  });

  it("leaves an open modal dialog its own wrap", () => {
    expect(pageWrapTarget(list, "last", false, true)).toBeNull();
    expect(pageWrapTarget(list, "first", true, true)).toBeNull();
  });
});
