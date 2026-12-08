import { describe, expect, it } from "vitest";
import {
  customValue,
  filterOptions,
  groupOptions,
  initials,
  keyStep,
  moveActive,
  normalizeLogin,
  normalizePlain,
  opensOnFocus,
  splitLegacy,
  uniqueOptions,
  type KeyContext,
  type PickerOption,
} from "./pickerModel";

const PEOPLE: readonly PickerOption[] = [
  { value: "eva", name: "Eva Berg", group: "recent" },
  { value: "maik", name: "Maik Lindstedt", group: "collaborators" },
  { value: "jonas-k", name: "Jonas Klein", group: "collaborators" },
  { value: "Maik", name: null, group: "search" },
  { value: "renovate-bot", group: "members" },
];

describe("filterOptions (#728)", () => {
  it("lists every group in group order and drops duplicates, the first spelling wins", () => {
    expect(filterOptions(PEOPLE, "", []).map((o) => o.value)).toEqual([
      "maik",
      "jonas-k",
      "renovate-bot",
      "eva",
    ]);
  });

  it("matches login and name, prefix matches first within a group", () => {
    expect(filterOptions(PEOPLE, "k", []).map((o) => o.value)).toEqual(["jonas-k", "maik"]);
    expect(filterOptions(PEOPLE, "berg", []).map((o) => o.value)).toEqual(["eva"]);
    expect(filterOptions(PEOPLE, "@MAI", []).map((o) => o.value)).toEqual(["maik"]);
  });

  it("hides values already chosen, ignoring case", () => {
    expect(filterOptions(PEOPLE, "", ["MAIK", "eva"]).map((o) => o.value)).toEqual([
      "jonas-k",
      "renovate-bot",
    ]);
  });

  it("groups consecutive options and keeps the flat index", () => {
    const groups = groupOptions(filterOptions(PEOPLE, "", []));
    expect(groups.map((g) => [g.group, g.items.map((i) => i.index)])).toEqual([
      ["collaborators", [0, 1]],
      ["members", [2]],
      ["recent", [3]],
    ]);
  });

  it("skips blank values", () => {
    expect(uniqueOptions([{ value: " ", group: "labels" }])).toEqual([]);
  });
});

describe("escape hatch (#728)", () => {
  it("offers typed text only when nothing offered or chosen equals it", () => {
    expect(customValue("@xyz", PEOPLE, [], normalizeLogin)).toBe("xyz");
    expect(customValue("MAIK", PEOPLE, [], normalizeLogin)).toBeNull();
    expect(customValue("xyz", PEOPLE, ["XYZ"], normalizeLogin)).toBeNull();
    expect(customValue("  ", PEOPLE, [], normalizeLogin)).toBeNull();
  });

  it("refuses logins no forge allows, but keeps labels with blanks", () => {
    expect(normalizeLogin("two words")).toBeNull();
    expect(normalizeLogin("a,b")).toBeNull();
    expect(normalizeLogin("dev.bot_1")).toBe("dev.bot_1");
    expect(normalizePlain(" an: mensch ")).toBe("an: mensch");
    expect(normalizePlain("bad\u0007")).toBeNull();
  });
});

describe("keyboard (#728)", () => {
  const ctx = (over: Partial<KeyContext>): KeyContext => ({
    open: true,
    active: -1,
    options: 3,
    custom: false,
    exact: -1,
    query: "",
    multiple: false,
    chosen: 0,
    ...over,
  });

  it("wraps arrow moves and reaches the escape hatch last", () => {
    expect(moveActive(-1, 3, "ArrowDown")).toBe(0);
    expect(moveActive(2, 3, "ArrowDown")).toBe(0);
    expect(moveActive(0, 3, "ArrowUp")).toBe(2);
    expect(moveActive(0, 0, "ArrowDown")).toBe(-1);
    expect(keyStep("ArrowUp", ctx({ custom: true, active: 0 }))).toEqual({
      kind: "move",
      active: 3,
    });
  });

  it("opens on an arrow at the first or the last option", () => {
    expect(keyStep("ArrowDown", ctx({ open: false }))).toEqual({ kind: "move", active: 0 });
    expect(keyStep("ArrowUp", ctx({ open: false }))).toEqual({ kind: "move", active: 2 });
  });

  it("takes the active option, the escape hatch or an exact match on Enter", () => {
    expect(keyStep("Enter", ctx({ active: 1 }))).toEqual({ kind: "pick", index: 1 });
    expect(keyStep("Enter", ctx({ active: 3, custom: true }))).toEqual({ kind: "pick", index: 3 });
    expect(keyStep("Enter", ctx({ exact: 2, query: "eva" }))).toEqual({ kind: "pick", index: 2 });
  });

  it("never lets unmatched text submit the form, and passes Enter on when empty", () => {
    expect(keyStep("Enter", ctx({ query: "zz", options: 0 }))).toEqual({ kind: "hold" });
    expect(keyStep("Enter", ctx({ open: false }))).toEqual({ kind: "none" });
  });

  it("closes on Escape first, clears the text second, then lets the dialog have it", () => {
    expect(keyStep("Escape", ctx({ query: "ma" }))).toEqual({ kind: "close" });
    expect(keyStep("Escape", ctx({ open: false, query: "ma" }))).toEqual({ kind: "clear" });
    expect(keyStep("Escape", ctx({ open: false }))).toEqual({ kind: "none" });
  });

  it("removes the last chip on Backspace in an empty multi field only", () => {
    expect(keyStep("Backspace", ctx({ multiple: true, chosen: 2 }))).toEqual({
      kind: "removeLast",
    });
    expect(keyStep("Backspace", ctx({ multiple: true, chosen: 2, query: "a" }))).toEqual({
      kind: "none",
    });
    expect(keyStep("Backspace", ctx({ chosen: 1 }))).toEqual({ kind: "none" });
  });
});

describe("legacy text to chips (#728)", () => {
  it("splits logins at commas, blanks and new lines, drops @ and duplicates", () => {
    expect(splitLegacy(" @maik, eva\njonas-k  ;MAIK,,", true)).toEqual(["maik", "eva", "jonas-k"]);
    expect(splitLegacy("", true)).toEqual([]);
  });

  it("keeps blanks inside labels", () => {
    expect(splitLegacy("an: mensch, prio hoch\nprio hoch", false)).toEqual([
      "an: mensch",
      "prio hoch",
    ]);
  });
});

describe("initials", () => {
  it("takes first and last name, else the login", () => {
    expect(initials("maik", "Maik Lindstedt")).toBe("ML");
    expect(initials("eva", "Eva")).toBe("E");
    expect(initials("jonas-k", null)).toBe("J");
    expect(initials("élan")).toBe("É");
  });
});

describe("opensOnFocus (#1163)", () => {
  it("opens the suggestions after a pointer press or with no input yet", () => {
    expect(opensOnFocus("pointer")).toBe(true);
    expect(opensOnFocus(undefined)).toBe(true);
  });

  it("keeps them closed when the keyboard reaches the field", () => {
    expect(opensOnFocus("keyboard")).toBe(false);
  });
});
