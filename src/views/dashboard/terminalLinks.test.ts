import { describe, expect, it, vi } from "vitest";
import {
  activateLink,
  clickOpens,
  findUrls,
  safeLinkUrl,
  urlsOnRow,
  type BufferLike,
  type LinkActions,
  type PointerUp,
} from "./terminalLinks";

vi.mock("../../core/log", () => ({ reportProblem: vi.fn() }));

const urls = (text: string) => findUrls(text).map((found) => found.url);

describe("plain URLs in terminal text", () => {
  it("finds http and https URLs with their place in the text", () => {
    expect(findUrls("Server: http://127.0.0.1:4780/de/ ready")).toEqual([
      { start: 8, end: 33, url: "http://127.0.0.1:4780/de/" },
    ]);
    expect(urls("a https://example.com/x?y=1#z b HTTP://Example.com")).toEqual([
      "https://example.com/x?y=1#z",
      "HTTP://Example.com",
    ]);
  });

  it("leaves sentence punctuation after a URL out", () => {
    expect(urls("See https://example.com/a.")).toEqual(["https://example.com/a"]);
    expect(urls("https://a.example/x, https://b.example/y; done")).toEqual([
      "https://a.example/x",
      "https://b.example/y",
    ]);
    expect(urls("Open http://localhost:3000: it runs")).toEqual(["http://localhost:3000"]);
    expect(urls("Really https://example.com/?!")).toEqual(["https://example.com/"]);
    expect(urls("'https://example.com/q' and **https://example.com/b**")).toEqual([
      "https://example.com/q",
      "https://example.com/b",
    ]);
  });

  it("keeps brackets the URL opened and drops those around it", () => {
    expect(urls("(see https://example.com/x)")).toEqual(["https://example.com/x"]);
    expect(urls("https://en.wikipedia.org/wiki/Rust_(language)")).toEqual([
      "https://en.wikipedia.org/wiki/Rust_(language)",
    ]);
    expect(urls("(https://en.wikipedia.org/wiki/Rust_(language)).")).toEqual([
      "https://en.wikipedia.org/wiki/Rust_(language)",
    ]);
    expect(urls("[docs](https://example.com/docs)")).toEqual(["https://example.com/docs"]);
    expect(urls("<https://example.com/a>")).toEqual(["https://example.com/a"]);
    expect(urls("https://example.com/a[0]")).toEqual(["https://example.com/a[0]"]);
  });

  it("ends at quotes, backticks and the frames agents draw", () => {
    expect(urls('href="https://example.com/a"')).toEqual(["https://example.com/a"]);
    expect(urls("`https://example.com/a`")).toEqual(["https://example.com/a"]);
    expect(urls("│https://example.com/a│")).toEqual(["https://example.com/a"]);
  });

  it("finds nothing without a host or with another scheme", () => {
    expect(urls("http:// and https://")).toEqual([]);
    expect(urls("ftp://example.com file:///etc/passwd javascript:alert(1)")).toEqual([]);
    expect(urls("myhttp://example.com")).toEqual([]);
  });
});

describe("URLs that may open", () => {
  it("are http or https with a host", () => {
    expect(safeLinkUrl("http://127.0.0.1:4780/de/")).toBe("http://127.0.0.1:4780/de/");
    expect(safeLinkUrl("https://example.com")).toBe("https://example.com/");
    expect(safeLinkUrl("file:///etc/passwd")).toBeNull();
    expect(safeLinkUrl("javascript:alert(1)")).toBeNull();
    expect(safeLinkUrl("mailto:a@example.com")).toBeNull();
    expect(safeLinkUrl("not a url")).toBeNull();
  });
});

// A buffer of rows, each `wrapped` when it continues the row above. A "\0" after a character
// stands for the empty second cell of a wide character.
function buffer(rows: readonly { text: string; wrapped?: boolean }[]): BufferLike {
  return {
    length: rows.length,
    getLine: (y) => {
      const row = rows[y];
      if (row === undefined) return undefined;
      const cells: { chars: string; width: number }[] = [];
      for (const char of row.text) {
        if (char === "\0") {
          const wide = cells.at(-1);
          if (wide !== undefined) wide.width = 2;
          cells.push({ chars: "", width: 0 });
        } else {
          cells.push({ chars: char, width: 1 });
        }
      }
      return {
        isWrapped: row.wrapped === true,
        length: cells.length,
        getCell: (x) => {
          const cell = cells[x];
          return cell === undefined
            ? undefined
            : { getChars: () => cell.chars, getWidth: () => cell.width };
        },
      };
    },
  };
}

describe("URLs on a buffer row", () => {
  it("give their range in cells, 1-based and end inclusive", () => {
    const rows = buffer([{ text: "go http://127.0.0.1:4780/de/ now" }]);
    expect(urlsOnRow(rows, 0)).toEqual([
      {
        url: "http://127.0.0.1:4780/de/",
        range: { start: { x: 4, y: 1 }, end: { x: 28, y: 1 } },
      },
    ]);
  });

  it("count wide characters before a URL as two cells", () => {
    const rows = buffer([{ text: "界\0 https://e.io" }]);
    expect(urlsOnRow(rows, 0)[0]?.range).toEqual({
      start: { x: 4, y: 1 },
      end: { x: 15, y: 1 },
    });
  });

  it("count an emoji of two UTF-16 units before a URL as its cells", () => {
    const rows = buffer([{ text: "🚀\0 https://e.io" }]);
    expect(urlsOnRow(rows, 0)[0]?.range.start).toEqual({ x: 4, y: 1 });
  });

  it("follow a URL the terminal wrapped onto the next row, from either row", () => {
    const rows = buffer([
      { text: "x https://exa" },
      { text: "mple.com/path", wrapped: true },
      { text: "https://next.example" },
    ]);
    const link = {
      url: "https://example.com/path",
      range: { start: { x: 3, y: 1 }, end: { x: 13, y: 2 } },
    };
    expect(urlsOnRow(rows, 0)).toEqual([link]);
    expect(urlsOnRow(rows, 1)).toEqual([link]);
    // A row the agent broke itself is a line of its own.
    expect(urlsOnRow(rows, 2).map((found) => found.url)).toEqual(["https://next.example"]);
  });

  it("leave a row without URLs and rows outside the buffer empty", () => {
    const rows = buffer([{ text: "nothing here" }]);
    expect(urlsOnRow(rows, 0)).toEqual([]);
    expect(urlsOnRow(rows, 5)).toEqual([]);
  });
});

const up = (over: Partial<PointerUp> = {}): PointerUp => ({
  clientX: 10,
  clientY: 10,
  button: 0,
  detail: 1,
  altKey: false,
  ...over,
});
const at = { clientX: 10, clientY: 10 };

describe("a click on a link", () => {
  it("opens on a plain primary click that stayed put", () => {
    expect(clickOpens(at, up(), false)).toBe(true);
    expect(clickOpens(at, up({ clientX: 13, clientY: 12 }), false)).toBe(true);
  });

  it("does not open after a drag, with a selection, or as a double click", () => {
    expect(clickOpens(at, up({ clientX: 40 }), false)).toBe(false);
    expect(clickOpens(at, up(), true)).toBe(false);
    expect(clickOpens(at, up({ detail: 2 }), false)).toBe(false);
    expect(clickOpens(at, up({ detail: 3 }), false)).toBe(false);
  });

  it("does not open on another button, an Option/Alt-click or without a press on it", () => {
    expect(clickOpens(at, up({ button: 1 }), false)).toBe(false);
    expect(clickOpens(at, up({ button: 2 }), false)).toBe(false);
    expect(clickOpens(at, up({ altKey: true }), false)).toBe(false);
    expect(clickOpens(null, up(), false)).toBe(false);
  });
});

describe("opening a link", () => {
  const actions = (over: Partial<LinkActions> = {}) => {
    const open = vi.fn(() => Promise.resolve());
    return {
      open,
      actions: { open, hasSelection: () => false, lastDown: () => at, ...over },
    };
  };

  it("opens the target through openUrl", () => {
    const { open, actions: act } = actions();
    expect(activateLink(act, up(), "http://127.0.0.1:4780/de/")).toBe(true);
    expect(open).toHaveBeenCalledWith("http://127.0.0.1:4780/de/");
  });

  it("opens with Cmd or Ctrl held too", () => {
    const { open, actions: act } = actions();
    const withKeys = { ...up(), metaKey: true, ctrlKey: true };
    expect(activateLink(act, withKeys, "https://example.com/")).toBe(true);
    expect(open).toHaveBeenCalledTimes(1);
  });

  it("refuses schemes other than http and https", () => {
    const { open, actions: act } = actions();
    for (const url of ["file:///etc/passwd", "javascript:alert(1)", "vscode://x", "mailto:a@b.c"]) {
      expect(activateLink(act, up(), url)).toBe(false);
    }
    expect(open).not.toHaveBeenCalled();
  });

  it("does not open while text is selected or after a drag", () => {
    const selected = actions({ hasSelection: () => true });
    expect(activateLink(selected.actions, up(), "https://example.com/")).toBe(false);
    expect(selected.open).not.toHaveBeenCalled();
    const dragged = actions();
    expect(activateLink(dragged.actions, up({ clientX: 200 }), "https://example.com/")).toBe(false);
    expect(dragged.open).not.toHaveBeenCalled();
  });

  it("reports a failed open without the URL", async () => {
    const { reportProblem } = await import("../../core/log");
    const open = vi.fn(() => Promise.reject(new Error("no")));
    activateLink(
      { open, hasSelection: () => false, lastDown: () => at },
      up(),
      "https://example.com/secret",
    );
    await Promise.resolve();
    await Promise.resolve();
    expect(reportProblem).toHaveBeenCalledWith("terminal: opening a link in the browser failed");
  });
});
