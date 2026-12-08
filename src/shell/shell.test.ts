import { describe, expect, it, vi } from "vitest";
import { markSeen, openUrl } from "../core/api";
import { markQuestionRead, openQuestion } from "./trayActions";
import {
  focusAfterAnswer,
  initialSelection,
  shellReducer,
  visiblePane,
  type ShellSelection,
} from "./selection";
import { layoutOf, sizeClassOf } from "./sizeClass";

vi.mock("../core/api", () => ({
  markSeen: vi.fn(() => Promise.resolve()),
  openUrl: vi.fn(() => Promise.resolve()),
}));

describe("sizeClassOf", () => {
  it.each([
    [0, "compact"],
    [559, "compact"],
    [560, "medium"],
    [899, "medium"],
    [900, "expanded"],
    [1279, "expanded"],
    [1280, "wide"],
    [3000, "wide"],
  ] as const)("%d -> %s", (w, c) => {
    expect(sizeClassOf(w)).toBe(c);
  });
});

describe("layoutOf", () => {
  it("compact tabs, medium rail, expanded/wide sidebar; the sheet covers only when narrow", () => {
    expect(layoutOf("compact")).toMatchObject({
      nav: "tabs",
      sideBySide: false,
      sheet: "cover",
    });
    expect(layoutOf("medium")).toMatchObject({
      nav: "rail",
      navLabels: true,
      sideBySide: false,
      sheet: "cover",
    });
    expect(layoutOf("expanded")).toMatchObject({
      nav: "sidebar",
      sideBySide: true,
      sheet: "partial",
    });
    expect(layoutOf("wide")).toEqual(layoutOf("expanded"));
  });
});

describe("shellReducer", () => {
  const s0 = initialSelection("questions");

  it.each(["compact", "medium", "expanded", "wide"] as const)(
    "select opens the detail sheet in %s",
    (sizeClass) => {
      const s = shellReducer(s0, { type: "select", id: "a", sizeClass });
      expect(s).toMatchObject({ selectedId: "a", detailOpen: true });
      expect(visiblePane(s, sizeClass)).toBe(layoutOf(sizeClass).sideBySide ? "both" : "detail");
    },
  );

  it("selecting another item while the sheet is open switches its content", () => {
    const s = shellReducer(s0, { type: "select", id: "a", sizeClass: "wide" });
    expect(shellReducer(s, { type: "select", id: "b", sizeClass: "wide" })).toEqual({
      section: "questions",
      selectedId: "b",
      detailOpen: true,
    });
  });

  it("back closes the sheet and keeps the selection, in every size class", () => {
    for (const sizeClass of ["compact", "medium", "expanded", "wide"] as const) {
      const s = shellReducer(s0, { type: "select", id: "a", sizeClass });
      const closed = shellReducer(s, { type: "back" });
      expect(closed).toEqual({ section: "questions", selectedId: "a", detailOpen: false });
      expect(visiblePane(closed, sizeClass)).toBe("list");
    }
  });

  it("a section change clears the selection", () => {
    const s: ShellSelection = { section: "questions", selectedId: "a", detailOpen: true };
    expect(shellReducer(s, { type: "section", section: "dashboard" })).toEqual(
      initialSelection("dashboard"),
    );
    expect(shellReducer(s, { type: "section", section: "questions" })).toBe(s);
  });

  it("resize narrow -> wide keeps the open sheet, now beside the uncovered list", () => {
    const s: ShellSelection = { section: "q", selectedId: "a", detailOpen: true };
    const r = shellReducer(s, { type: "resize", from: "compact", to: "expanded" });
    expect(r.selectedId).toBe("a");
    expect(visiblePane(r, "expanded")).toBe("both");
  });

  it("resize wide -> narrow keeps the open sheet covering; a closed one stays closed", () => {
    const open: ShellSelection = { section: "q", selectedId: "a", detailOpen: true };
    expect(
      visiblePane(shellReducer(open, { type: "resize", from: "wide", to: "compact" }), "compact"),
    ).toBe("detail");
    const closed: ShellSelection = { section: "q", selectedId: "a", detailOpen: false };
    const r = shellReducer(closed, { type: "resize", from: "wide", to: "compact" });
    expect(visiblePane(r, "compact")).toBe("list");
    expect(r.selectedId).toBe("a");
    const none = shellReducer(s0, { type: "resize", from: "wide", to: "compact" });
    expect(visiblePane(none, "compact")).toBe("list");
  });

  it("resize within the same layout mode is a no-op", () => {
    const s: ShellSelection = { section: "q", selectedId: "a", detailOpen: true };
    expect(shellReducer(s, { type: "resize", from: "compact", to: "medium" })).toBe(s);
    expect(shellReducer(s, { type: "resize", from: "expanded", to: "wide" })).toBe(s);
  });

  it("a closed sheet without a selection shows the list in every size class", () => {
    for (const sizeClass of ["compact", "medium", "expanded", "wide"] as const) {
      expect(visiblePane(s0, sizeClass)).toBe("list");
    }
  });
});

describe("tray quick actions", () => {
  it("open uses the issue URL, mark read uses the core's question key", async () => {
    await openQuestion({ url: "https://f/o/r/issues/7" });
    expect(openUrl).toHaveBeenCalledWith("https://f/o/r/issues/7");
    await markQuestionRead("acc", { repo: "o/r", number: 7 });
    expect(markSeen).toHaveBeenCalledWith("acc", ["q:o/r#7"]);
  });
});

describe("focusAfterAnswer", () => {
  it.each([
    ["the next row when the answered one left the list", ["a", "b", "c"], "b", ["a", "c"], "c"],
    [
      "the next row when the answered one is still listed",
      ["a", "b", "c"],
      "b",
      ["a", "c", "b"],
      "c",
    ],
    ["the row before when the last one was answered", ["a", "b", "c"], "c", ["a", "b"], "b"],
    ["a later row when the next one left too", ["a", "b", "c", "d"], "b", ["a", "d"], "d"],
    ["any shown row when the answered one was unknown", ["a", "b"], null, ["b"], "b"],
    ["any shown row when nothing before is left", ["a", "b"], "a", ["x"], "x"],
    ["nothing when only the answered row is left", ["a"], "a", ["a"], null],
    ["nothing when the list is empty", ["a", "b"], "a", [], null],
  ] as const)("%s", (_, before, answered, now, expected) => {
    expect(focusAfterAnswer(before, answered, now)).toBe(expected);
  });
});
