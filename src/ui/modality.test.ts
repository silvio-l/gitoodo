import { describe, expect, it } from "vitest";
import { modalityOf } from "./modality";

describe("modalityOf (#337)", () => {
  it("switches to keyboard on navigation keys and to pointer on presses", () => {
    expect(modalityOf("keydown", "ArrowDown")).toBe("keyboard");
    expect(modalityOf("keydown", "Tab")).toBe("keyboard");
    expect(modalityOf("pointerdown")).toBe("pointer");
  });

  it("keeps the modality for modifier keys and other events", () => {
    expect(modalityOf("keydown", "Meta")).toBeNull();
    expect(modalityOf("keydown", "Shift")).toBeNull();
    expect(modalityOf("focus")).toBeNull();
  });
});
