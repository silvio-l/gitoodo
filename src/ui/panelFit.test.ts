import { describe, expect, it } from "vitest";
import {
  MENU_MIN_HEIGHT,
  PANEL_MIN_HEIGHT,
  menuRoom,
  menuTopLimit,
  panelMaxHeight,
} from "./panelFit";

describe("panelMaxHeight (#1162)", () => {
  it("keeps the stylesheet cap when the panel fits above the view's end", () => {
    expect(panelMaxHeight(100, 700, 400)).toBeNull();
  });

  it("ends the panel above the view's end at the smallest window", () => {
    // 400 x 320: the panel starts at 166 px, the list view ends at 263 px above the status bar.
    expect(panelMaxHeight(166, 263, 224)).toBe(PANEL_MIN_HEIGHT);
    expect(panelMaxHeight(100, 263, 224)).toBe(155);
  });

  it("never shrinks below the minimum height", () => {
    expect(panelMaxHeight(250, 263, 224)).toBe(PANEL_MIN_HEIGHT);
  });
});

describe("menuRoom (#1162)", () => {
  it("takes only the visible room of a very short list", () => {
    // 400 x 320: the repository list shows from 278 px to 395 px above the status bar.
    expect(menuRoom(278, 395, 8)).toBe(109);
  });

  it("keeps one row when there is hardly any room", () => {
    expect(menuRoom(380, 395, 8)).toBe(MENU_MIN_HEIGHT);
  });
});

describe("menuTopLimit (#1162)", () => {
  it("keeps the menu below the list's top while it fits there", () => {
    expect(menuTopLimit(100, 60, 400, 200, 8)).toBe(100);
  });

  it("lets the menu use the whole scrolling view when the list leaves too little room", () => {
    // 400 x 320: the list starts at 243 px, the status bar at 267 px, the view at 72 px.
    expect(menuTopLimit(243, 72, 267, 160, 8)).toBe(72);
  });
});
