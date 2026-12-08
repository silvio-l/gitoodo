import { describe, expect, it } from "vitest";
import {
  clampWidth,
  clickWidth,
  dragWidth,
  keyWidth,
  paneBounds,
  paneWidthKey,
  parsePaneWidth,
  PANE_STEP,
  PANE_STEP_LARGE,
} from "./paneWidth";

describe("pane divider width", () => {
  it("bounds the pane by its own minimum and what the panes behind it need", () => {
    expect(paneBounds(1000, 260, 320)).toEqual({ min: 260, max: 679 });
    // Too small a container keeps the pane at its minimum instead of an inverted range.
    expect(paneBounds(400, 260, 320)).toEqual({ min: 260, max: 260 });
    const bounds = { min: 200, max: 500 };
    expect(clampWidth(120, bounds)).toBe(200);
    expect(clampWidth(640, bounds)).toBe(500);
    expect(clampWidth(300.4, bounds)).toBe(300);
  });

  it("follows the pointer, mirrored right to left, within the bounds", () => {
    const bounds = { min: 200, max: 500 };
    expect(dragWidth(300, 40, false, bounds)).toBe(340);
    expect(dragWidth(300, 40, true, bounds)).toBe(260);
    expect(dragWidth(300, -400, false, bounds)).toBe(200);
    expect(dragWidth(300, -400, true, bounds)).toBe(500);
  });

  it("steps with the arrow keys, jumps with Home and End, resets with Enter", () => {
    const bounds = { min: 200, max: 500 };
    const ltr = { shift: false, rtl: false };
    expect(keyWidth("ArrowRight", 300, bounds, ltr)).toBe(300 + PANE_STEP);
    expect(keyWidth("ArrowLeft", 300, bounds, ltr)).toBe(300 - PANE_STEP);
    expect(keyWidth("ArrowRight", 300, bounds, { shift: true, rtl: false })).toBe(
      300 + PANE_STEP_LARGE,
    );
    expect(keyWidth("ArrowLeft", 300, bounds, { shift: false, rtl: true })).toBe(300 + PANE_STEP);
    expect(keyWidth("ArrowRight", 490, bounds, ltr)).toBe(500);
    expect(keyWidth("Home", 300, bounds, ltr)).toBe(200);
    expect(keyWidth("End", 300, bounds, ltr)).toBe(500);
    expect(keyWidth("Enter", 300, bounds, ltr)).toBe("reset");
    expect(keyWidth("ArrowUp", 300, bounds, ltr)).toBeNull();
  });

  it("cycles minimum, default and maximum with single clicks", () => {
    const bounds = { min: 200, max: 500 };
    expect(clickWidth(200, 300, bounds)).toBe("reset");
    expect(clickWidth(300, 300, bounds)).toBe(500);
    expect(clickWidth(500, 300, bounds)).toBe(200);
    // A dragged width in between goes to the next preset above it.
    expect(clickWidth(250, 300, bounds)).toBe("reset");
    expect(clickWidth(420, 300, bounds)).toBe(500);
    // A default at the maximum (small window) still leaves minimum and maximum one click apart.
    expect(clickWidth(200, 900, bounds)).toBe("reset");
    expect(clickWidth(500, 900, bounds)).toBe(200);
  });

  it("stores one width per divider and ignores unusable stored values", () => {
    expect(paneWidthKey("sidebar")).not.toBe(paneWidthKey("questions"));
    expect(parsePaneWidth("312")).toBe(312);
    expect(parsePaneWidth(null)).toBeNull();
    expect(parsePaneWidth("")).toBeNull();
    expect(parsePaneWidth("wide")).toBeNull();
    expect(parsePaneWidth("-40")).toBeNull();
  });
});
