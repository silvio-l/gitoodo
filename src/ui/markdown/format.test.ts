import { describe, expect, it } from "vitest";
import {
  continueList,
  enterInList,
  insertBlock,
  insertLink,
  toggleTask,
  toggleWrap,
} from "./format";

describe("toggleWrap", () => {
  it("wraps the selection and keeps it selected", () => {
    expect(toggleWrap("a word b", 2, 6, "**")).toEqual({ text: "a **word** b", from: 4, to: 8 });
  });

  it("unwraps a selection inside the marks and a selection with them", () => {
    expect(toggleWrap("a **word** b", 4, 8, "**")).toEqual({ text: "a word b", from: 2, to: 6 });
    expect(toggleWrap("a **word** b", 2, 10, "**")).toEqual({ text: "a word b", from: 2, to: 6 });
  });

  it("puts the cursor between a pair without a selection", () => {
    expect(toggleWrap("ab", 1, 1, "`")).toEqual({ text: "a``b", from: 2, to: 2 });
  });
});

describe("insertLink", () => {
  it("makes the selection the text and selects the address to type over", () => {
    const edit = insertLink("see docs", 4, 8);
    expect(edit.text).toBe("see [docs](url)");
    expect(edit.text.slice(edit.from, edit.to)).toBe("url");
  });

  it("takes a selected address as the link and leaves the text to type", () => {
    const edit = insertLink("https://x.test/a", 0, 16);
    expect(edit.text).toBe("[](https://x.test/a)");
    expect(edit.from).toBe(1);
  });
});

describe("lists", () => {
  it("continues bullets, numbers and task items", () => {
    expect(continueList("- one")).toBe("- ");
    expect(continueList("  * one")).toBe("  * ");
    expect(continueList("9. nine")).toBe("10. ");
    expect(continueList("- [x] done")).toBe("- [ ] ");
    expect(continueList("plain")).toBeNull();
  });

  it("ends the list on an empty item", () => {
    expect(continueList("- ")).toBe("");
    expect(enterInList("- a\n- ", 6)).toEqual({ text: "- a\n", from: 4, to: 4 });
  });

  it("only continues at the end of the line", () => {
    expect(enterInList("- one", 5)).toEqual({ text: "- one\n- ", from: 8, to: 8 });
    expect(enterInList("- one", 3)).toBeNull();
    expect(enterInList("text", 4)).toBeNull();
  });
});

describe("insertBlock", () => {
  it("puts the insert on lines of its own", () => {
    expect(insertBlock("ab", 1, 1, "![x](attachment:f1)").text).toBe("a\n![x](attachment:f1)\nb");
    expect(insertBlock("", 0, 0, "X")).toEqual({ text: "X\n", from: 2, to: 2 });
    expect(insertBlock("a\n", 2, 2, "X").text).toBe("a\nX\n");
  });
});

describe("toggleTask", () => {
  it("checks and unchecks the box at the marker", () => {
    expect(toggleTask("- [ ] a", 2)).toBe("- [x] a");
    expect(toggleTask("- [X] a", 2)).toBe("- [ ] a");
    expect(toggleTask("- a", 2)).toBeNull();
  });
});
