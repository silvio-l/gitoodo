import { describe, expect, it } from "vitest";
import {
  addShape,
  arrowHead,
  clampRect,
  clearCrop,
  concealBlock,
  EMPTY_HISTORY,
  edited,
  editedName,
  historyKey,
  nextCounter,
  outputRect,
  rectBetween,
  redo,
  setCrop,
  strokeWidth,
  toolForKey,
  TOOL_KEYS,
  TOOLS,
  undo,
  type Shape,
} from "./model";
import { captureName, fromBase64, parseCapture } from "./capture";

const counter = (n: number): Shape => ({ kind: "counter", at: { x: n, y: n }, n, color: "red" });

describe("annotation history", () => {
  it("undoes and redoes every mark, a new mark drops what was undone", () => {
    let h = addShape(EMPTY_HISTORY, counter(1));
    h = addShape(h, counter(2));
    expect(h.present.shapes).toHaveLength(2);
    h = undo(h);
    expect(h.present.shapes).toHaveLength(1);
    h = redo(h);
    expect(h.present.shapes).toHaveLength(2);
    h = undo(undo(h));
    expect(h.present.shapes).toHaveLength(0);
    expect(undo(h)).toBe(h);
    h = addShape(h, counter(3));
    expect(h.future).toEqual([]);
    expect(redo(h)).toBe(h);
  });

  it("crops as one step and ignores a crop that is only a click", () => {
    const rect = { x: 10, y: 10, width: 50, height: 40 };
    const cropped = setCrop(EMPTY_HISTORY, rect);
    expect(cropped.present.crop).toEqual(rect);
    expect(setCrop(EMPTY_HISTORY, { x: 1, y: 1, width: 2, height: 80 })).toBe(EMPTY_HISTORY);
    expect(clearCrop(cropped).present.crop).toBeNull();
    expect(undo(clearCrop(cropped)).present.crop).toEqual(rect);
    expect(clearCrop(EMPTY_HISTORY)).toBe(EMPTY_HISTORY);
  });

  it("counts the step markers on from the highest one", () => {
    expect(nextCounter([])).toBe(1);
    expect(nextCounter([counter(1), counter(4)])).toBe(5);
  });

  it("keeps an unmarked picture as it was", () => {
    expect(edited(EMPTY_HISTORY.present)).toBe(false);
    expect(edited(addShape(EMPTY_HISTORY, counter(1)).present)).toBe(true);
  });
});

describe("geometry", () => {
  it("spans a rectangle whichever way the drag went", () => {
    expect(rectBetween({ x: 30, y: 5 }, { x: 10, y: 25 })).toEqual({
      x: 10,
      y: 5,
      width: 20,
      height: 20,
    });
  });

  it("clips a rectangle to the picture", () => {
    expect(clampRect({ x: -10, y: 90, width: 50, height: 50 }, 100, 100)).toEqual({
      x: 0,
      y: 90,
      width: 40,
      height: 10,
    });
  });

  it("saves the crop, else the whole picture", () => {
    const crop = { x: 10, y: 20, width: 30, height: 40 };
    expect(outputRect({ shapes: [], crop: null }, 200, 100)).toEqual({
      x: 0,
      y: 0,
      width: 200,
      height: 100,
    });
    expect(outputRect({ shapes: [], crop }, 200, 100)).toEqual(crop);
  });

  it("weighs marks by the picture, a Retina shot gets thicker lines", () => {
    expect(strokeWidth(100, 100)).toBe(2);
    expect(strokeWidth(2880, 1800)).toBeGreaterThan(strokeWidth(1440, 900));
  });

  it("conceals in blocks too coarse to read", () => {
    expect(concealBlock(300, 200)).toBe(12);
    expect(concealBlock(2880, 1800)).toBe(30);
  });

  it("points the arrow head back along the shaft", () => {
    const [left, right] = arrowHead({ x: 0, y: 0 }, { x: 100, y: 0 }, 4);
    expect(left.x).toBeLessThan(100);
    expect(right.x).toBeLessThan(100);
    expect(left.y).toBeCloseTo(-right.y);
  });
});

describe("keys", () => {
  it("gives every tool its own key", () => {
    expect(new Set(TOOLS.map((tool) => TOOL_KEYS[tool])).size).toBe(TOOLS.length);
    expect(toolForKey({ key: "A", metaKey: false, ctrlKey: false, altKey: false })).toBe("arrow");
    expect(toolForKey({ key: "c", metaKey: true, ctrlKey: false, altKey: false })).toBeNull();
    expect(toolForKey({ key: "x", metaKey: false, ctrlKey: false, altKey: false })).toBeNull();
  });

  it("undoes with the system's shortcut", () => {
    const key = (k: string, mods: Partial<Record<"meta" | "ctrl" | "shift", boolean>>) => ({
      key: k,
      metaKey: mods.meta === true,
      ctrlKey: mods.ctrl === true,
      altKey: false,
      shiftKey: mods.shift === true,
    });
    expect(historyKey(key("z", { meta: true }), true)).toBe("undo");
    expect(historyKey(key("z", { meta: true, shift: true }), true)).toBe("redo");
    expect(historyKey(key("z", { ctrl: true }), true)).toBeNull();
    expect(historyKey(key("z", { ctrl: true }), false)).toBe("undo");
    expect(historyKey(key("y", { ctrl: true }), false)).toBe("redo");
  });
});

describe("files", () => {
  it("names the marked picture as a PNG of the same stem", () => {
    expect(editedName("bug.jpg")).toBe("bug.png");
    expect(editedName("screenshot-1.png")).toBe("screenshot-1.png");
    expect(editedName(".jpg")).toBe("screenshot.png");
  });

  it("names a capture like a pasted screenshot", () => {
    expect(captureName(new Date(2026, 10, 23, 14, 5, 1))).toBe("screenshot-2026-11-23-140501.png");
  });

  it("reads the core's capture answer", () => {
    expect(parseCapture({ kind: "ok", data: "iVBOR" })).toEqual({ kind: "ok", data: "iVBOR" });
    expect(parseCapture({ kind: "ok", data: "" })).toEqual({ kind: "failed" });
    expect(parseCapture({ kind: "cancelled" })).toEqual({ kind: "cancelled" });
    expect(parseCapture({ kind: "unsupported" })).toEqual({ kind: "unsupported" });
    expect(parseCapture("nonsense")).toEqual({ kind: "failed" });
  });

  it("turns Base64 back into bytes", () => {
    expect([...fromBase64("iVBORw==")]).toEqual([0x89, 0x50, 0x4e, 0x47]);
  });
});
