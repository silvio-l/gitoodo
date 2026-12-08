import { EditorSelection, EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { editing, markdownLanguage, pieces, type Piece } from "./live";

function stateOf(doc: string, cursor = doc.length): EditorState {
  return EditorState.create({
    doc,
    extensions: [markdownLanguage],
    selection: EditorSelection.cursor(cursor),
  });
}

function text(state: EditorState, piece: Piece): string {
  return piece.kind === "line" ? "" : state.doc.sliceString(piece.from, piece.to);
}

describe("pieces", () => {
  it("styles headings and hides their mark with the space", () => {
    const state = stateOf("## Title");
    const found = pieces(state);
    expect(found).toContainEqual({ kind: "line", at: 0, style: "h2" });
    const mark = found.find((p) => p.kind === "mark");
    expect(mark && text(state, mark)).toBe("## ");
  });

  it("styles bold, italic, code and strike with their marks", () => {
    const state = stateOf("**b** _i_ `c` ~~s~~");
    const styles = pieces(state)
      .filter((p) => p.kind === "span")
      .map((p) => p.style);
    expect(styles).toEqual(["strong", "em", "code", "strike"]);
    const marks = pieces(state).filter((p) => p.kind === "mark");
    expect(marks.map((m) => text(state, m))).toEqual(["**", "**", "_", "_", "`", "`", "~~", "~~"]);
  });

  it("keeps a link's text and hides its address", () => {
    const state = stateOf("see [docs](https://x.test)");
    const marks = pieces(state).filter((p) => p.kind === "mark");
    expect(marks.map((m) => text(state, m))).toEqual(["[", "](https://x.test)"]);
  });

  it("finds task boxes and their state", () => {
    const found = pieces(stateOf("- [ ] open\n- [x] done")).filter((p) => p.kind === "task");
    expect(found.map((p) => p.done)).toEqual([false, true]);
    const state = stateOf("- [ ] open\n", 0);
    const bullet = pieces(state).find((p) => p.kind === "mark");
    expect(bullet && text(state, bullet)).toBe("- ");
  });

  it("finds images with their address as written", () => {
    const found = pieces(stateOf("![shot](attachment:f1)"));
    expect(found).toContainEqual({
      kind: "image",
      from: 0,
      to: 22,
      alt: "shot",
      url: "attachment:f1",
    });
  });

  it("styles every line of a code block and keeps its fences", () => {
    const found = pieces(stateOf("```\nx\n```"));
    expect(found.filter((p) => p.kind === "line")).toHaveLength(3);
    expect(found.some((p) => p.kind === "mark")).toBe(false);
  });
});

describe("editing", () => {
  it("is true on the cursor's line only", () => {
    const state = stateOf("**a**\n**b**", 2);
    expect(editing(state, 0, 2)).toBe(true);
    expect(editing(state, 6, 8)).toBe(false);
  });
});
