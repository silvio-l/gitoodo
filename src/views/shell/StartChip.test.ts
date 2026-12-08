import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LANGS, formatPercent, setLanguage, t } from "../../i18n";
import {
  onReopenStartDialog,
  publishStartBackground,
  reopenStartDialog,
} from "../../state/startBackground";
import { START_CHIP_ID, StartChip, StartChipView, startChipText } from "./StartChip";

afterEach(() => {
  publishStartBackground({ loading: false, fraction: 0 });
});

describe("start chip (#1421)", () => {
  it("shows nothing while the dialog is open or the start is through", () => {
    expect(renderToStaticMarkup(createElement(StartChip))).toBe("");
  });

  it("says how far the start is once the dialog was closed", () => {
    setLanguage("de");
    publishStartBackground({ loading: true, fraction: 0.426 });
    const html = renderToStaticMarkup(createElement(StartChip)).replace(/[\u00a0\u202f]/g, " ");
    expect(html).toContain('data-testid="start-chip"');
    expect(html).toContain("Lädt noch · 42 %");
    expect(html).toContain("inline-size:42%");
  });

  it("opens the dialog again on a click", () => {
    const reopen = vi.fn();
    const stop = onReopenStartDialog(reopen);
    reopenStartDialog();
    stop();
    reopenStartDialog();
    expect(reopen).toHaveBeenCalledTimes(1);
  });

  it("is reached by Tab and opened with Enter or Space: a plain button (#1692)", () => {
    setLanguage("de");
    const html = renderToStaticMarkup(createElement(StartChipView, { fraction: 0.5 }));
    const button = /<button[^>]*>/.exec(html)?.[0] ?? "";
    expect(button).toContain('type="button"');
    expect(button).not.toContain("tabindex");
    expect(button).not.toContain("disabled");
    expect(button).toContain('aria-description="Lädt im Hintergrund weiter.');
  });

  it("has a polite live region beside it, so its text is spoken (#1692)", () => {
    const html = renderToStaticMarkup(createElement(StartChipView, { fraction: 0.5 }));
    expect(html).toContain(`data-testid="${START_CHIP_ID}-live"`);
    expect(html).toMatch(/role="status"[^>]*aria-live="polite"/);
    // The region lies beside the button, not inside it (a button's text is not announced).
    expect(html.indexOf("</button>")).toBeLessThan(html.indexOf('role="status"'));
  });

  it("speaks the same words it shows, in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      expect(startChipText(0.426)).toBe(
        t("startDialog.background", { percent: formatPercent(42) }),
      );
    }
    setLanguage("de");
  });
});
