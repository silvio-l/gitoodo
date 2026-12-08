import { describe, expect, it } from "vitest";
import type { Prompt } from "../../core/promptsApi";
import {
  allTags,
  excerpt,
  insertText,
  parseTags,
  pickerOrder,
  searchPrompts,
  titleOrder,
} from "./promptModel";

function prompt(id: string, title: string, text: string, tags: string[] = [], used?: number) {
  const p: Prompt = { id, title, text, tags, ...(used === undefined ? {} : { used_ms: used }) };
  return p;
}

const LIB = [
  prompt("a", "Code-Review", "Prüfe den Diff auf Fehler.", ["review"]),
  prompt("b", "Tests schreiben", "Schreibe Tests für die Änderung, dann den Code.", ["tests"]),
  prompt("c", "Plan", "Erst planen, dann review der Schritte.", [], 10),
];

describe("searchPrompts", () => {
  it("keeps all for an empty query", () => {
    expect(searchPrompts(LIB, "  ")).toHaveLength(3);
  });

  it("needs every word and ranks title and tag hits first", () => {
    expect(searchPrompts(LIB, "review").map((p) => p.id)).toEqual(["a", "c"]);
    expect(searchPrompts(LIB, "review plan").map((p) => p.id)).toEqual(["c"]);
  });

  it("ignores case and accents", () => {
    expect(searchPrompts(LIB, "DIFF").map((p) => p.id)).toEqual(["a"]);
    expect(searchPrompts(LIB, "anderung").map((p) => p.id)).toEqual(["b"]);
  });

  it("matches #tag against tags only", () => {
    expect(searchPrompts(LIB, "#review").map((p) => p.id)).toEqual(["a"]);
    expect(searchPrompts(LIB, "#plan")).toEqual([]);
  });
});

describe("order", () => {
  it("puts recently used prompts first, then by title", () => {
    expect(pickerOrder(LIB).map((p) => p.id)).toEqual(["c", "a", "b"]);
    expect(titleOrder(LIB).map((p) => p.id)).toEqual(["a", "c", "b"]);
  });
});

describe("tags", () => {
  it("lists each tag once and reads the tag field", () => {
    expect(allTags([...LIB, prompt("d", "x", "y", ["Review", "git"])])).toEqual([
      "git",
      "review",
      "tests",
    ]);
    expect(parseTags(" #review, ,git ,")).toEqual(["review", "git"]);
  });
});

describe("excerpt", () => {
  it("flattens and shortens", () => {
    expect(excerpt("a\n\n b")).toBe("a b");
    expect(excerpt("x".repeat(200), 10)).toBe(`${"x".repeat(9)}…`);
  });
});

describe("insertText", () => {
  it("fills an empty draft", () => {
    expect(insertText("", 0, 0, "Hi")).toEqual({ value: "Hi", caret: 2 });
  });

  it("puts the prompt on its own lines inside a draft", () => {
    expect(insertText("before after", 6, 7, "P")).toEqual({
      value: "before\n\nP\n\nafter",
      caret: 9,
    });
    expect(insertText("line\n", 5, 5, "P")).toEqual({ value: "line\nP", caret: 6 });
  });

  it("replaces a selection and clamps the range", () => {
    expect(insertText("abc", 0, 3, "X").value).toBe("X");
    expect(insertText("abc", 10, 2, "X").value).toBe("abc\n\nX");
  });
});
