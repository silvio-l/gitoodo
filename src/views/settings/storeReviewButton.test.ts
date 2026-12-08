import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { RatingStatus } from "../../core/api";
import { StoreReviewButton } from "./StoreReviewButton";

function render(status: RatingStatus | null): string {
  return renderToStaticMarkup(
    createElement(StoreReviewButton, { status, disabled: false, onClick: () => undefined }),
  );
}

describe("store review button (#712)", () => {
  it("is not in the DOM without a store build and ID", () => {
    expect(render(null)).toBe("");
    expect(render({ available: false, declined: false })).toBe("");
    expect(render({ available: true, declined: false, review_store: null })).toBe("");
  });

  it("names the store of the build", () => {
    const apple = render({ available: true, declined: true, review_store: "apple" });
    expect(apple).toContain('data-testid="settings-rate-store"');
    expect(apple).toContain("App Store");
    const ms = render({ available: true, declined: false, review_store: "microsoft" });
    expect(ms).toContain('data-testid="settings-rate-store"');
    expect(ms).toContain("Microsoft Store");
  });
});
