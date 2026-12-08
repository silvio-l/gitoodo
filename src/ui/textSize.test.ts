import { describe, expect, it } from "vitest";
import type { KeyInput } from "./shortcuts";
import { DEFAULT_TEXT_SIZE, stepTextSize, TEXT_SIZES, textSizeKey, textSizeOf } from "./textSize";

function press(key: string, mods: Partial<KeyInput> = {}): KeyInput {
  return { key, code: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods };
}

describe("text size (#1079, WCAG 1.4.4)", () => {
  it("reaches 200 % in steps from the default and back", () => {
    expect(TEXT_SIZES[0]).toBe(DEFAULT_TEXT_SIZE);
    expect(TEXT_SIZES.at(-1)).toBe(200);
    let size = DEFAULT_TEXT_SIZE;
    const up: number[] = [];
    for (let i = 0; i < 8; i += 1) {
      size = stepTextSize(size, 1);
      up.push(size);
    }
    expect(up).toEqual([110, 125, 150, 175, 200, 200, 200, 200]);
    expect(stepTextSize(200, -1)).toBe(175);
    expect(stepTextSize(100, -1)).toBe(100);
    expect(stepTextSize(175, 0)).toBe(100);
  });

  it("moves a size between two steps to its neighbour", () => {
    expect(stepTextSize(130, 1)).toBe(150);
    expect(stepTextSize(130, -1)).toBe(125);
  });

  it("reads an absent size as the default", () => {
    expect(textSizeOf({})).toBe(100);
    expect(textSizeOf({ text_size: 150 })).toBe(150);
  });

  it("enlarges with = and +, shrinks with -, resets with 0, also while typing", () => {
    expect(textSizeKey(press("=", { metaKey: true }), true)).toBe(1);
    expect(textSizeKey(press("+", { metaKey: true, shiftKey: true }), true)).toBe(1);
    expect(textSizeKey(press("-", { metaKey: true }), true)).toBe(-1);
    expect(textSizeKey(press("0", { metaKey: true }), true)).toBe(0);
    expect(textSizeKey(press("+", { ctrlKey: true }), false)).toBe(1);
    expect(textSizeKey(press("-", { ctrlKey: true }), false)).toBe(-1);
    expect(textSizeKey(press("0", { ctrlKey: true }), false)).toBe(0);
  });

  it("leaves plain keys and Ctrl on macOS alone", () => {
    expect(textSizeKey(press("-"), true)).toBeNull();
    expect(textSizeKey(press("+"), false)).toBeNull();
    // Ctrl keys inside the terminal belong to the agent on macOS.
    expect(textSizeKey(press("-", { ctrlKey: true }), true)).toBeNull();
    expect(textSizeKey(press("=", { metaKey: true, altKey: true }), true)).toBeNull();
  });
});
