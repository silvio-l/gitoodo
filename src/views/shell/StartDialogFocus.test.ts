import { describe, expect, it } from "vitest";
import { focusReturn } from "./StartDialog";

describe("start dialog hands the focus back (#1692)", () => {
  it("goes back to the element that had the focus before it opened", () => {
    expect(focusReturn({ openerThere: true, fromChip: false, chipThere: false, lost: true })).toBe(
      "opener",
    );
  });

  it("goes to the chip shown again when it was opened from the chip", () => {
    expect(focusReturn({ openerThere: false, fromChip: true, chipThere: true, lost: true })).toBe(
      "chip",
    );
    // The start went through meanwhile: no chip, the page takes it.
    expect(focusReturn({ openerThere: false, fromChip: true, chipThere: false, lost: true })).toBe(
      "page",
    );
  });

  it("lands on the page when nothing had the focus at the start", () => {
    expect(focusReturn({ openerThere: false, fromChip: false, chipThere: true, lost: true })).toBe(
      "page",
    );
  });

  it("leaves the focus where something else put it meanwhile", () => {
    expect(focusReturn({ openerThere: true, fromChip: false, chipThere: true, lost: false })).toBe(
      "stay",
    );
  });
});
