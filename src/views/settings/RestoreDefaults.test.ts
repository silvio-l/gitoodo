import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { Settings } from "../../core/types";
import { RestoreDefaults } from "./RestoreDefaults";

function render(restored: boolean): string {
  return renderToStaticMarkup(
    createElement(RestoreDefaults, {
      page: "theme",
      settings: {} as Settings,
      restored,
      onRestored: () => undefined,
    }),
  );
}

describe("RestoreDefaults confirmation (#1329)", () => {
  it("renders a focusable status so it can be scrolled to and focused after the reset", () => {
    const html = render(true);
    const tag = /<p\s[^>]*role="status"[^>]*>/.exec(html)?.[0] ?? "";
    expect(tag).toContain('tabindex="-1"');
    expect(html).toContain("settings-theme-restore-defaults-status");
  });
});
