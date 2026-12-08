import { describe, expect, it } from "vitest";
import { isTruncated, titleWhenTruncated } from "./truncation";

const box = (scrollWidth: number, clientWidth: number) =>
  ({ scrollWidth, clientWidth }) as unknown as Element;

describe("titleWhenTruncated", () => {
  it("names the full text only while the label is cut off", () => {
    expect(titleWhenTruncated(box(300, 120), "acme/release-notes")).toBe("acme/release-notes");
    expect(titleWhenTruncated(box(120, 120), "acme/release-notes")).toBe("");
    expect(titleWhenTruncated(null, "o/r")).toBe("");
  });

  it("counts a label wider than its box as cut off", () => {
    expect(isTruncated({ scrollWidth: 121, clientWidth: 120 })).toBe(true);
    expect(isTruncated({ scrollWidth: 80, clientWidth: 120 })).toBe(false);
  });
});
