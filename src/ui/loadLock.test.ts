import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setLanguage, t } from "../i18n";
import { Button, ignoreBusyClick } from "./Button";
import { loadLock } from "./loadLock";

afterEach(() => {
  setLanguage("en");
});

describe("actions locked while their data loads (#1692)", () => {
  it("say why on hover and to screen readers, and read as unavailable", () => {
    expect(loadLock("Still loading …")).toEqual({
      "aria-disabled": true,
      "aria-description": "Still loading …",
      title: "Still loading …",
      "data-locked": true,
    });
    expect(loadLock("Still loading …", "Pause 3 repos").title).toBe(
      "Pause 3 repos: Still loading …",
    );
  });

  it("keep a locked button focusable and ignore its click", () => {
    setLanguage("de");
    const reason = t("startDialog.lockedRelease");
    expect(reason).toMatch(/^Lädt noch …/);
    const onClick = vi.fn();
    const element = Button({ variant: "secondary", locked: reason, onClick, children: "Planen" });
    const props = element.props as { onClick?: unknown };
    expect(props.onClick).toBe(ignoreBusyClick);
    const html = renderToStaticMarkup(
      createElement(Button, { variant: "secondary", locked: reason, children: "Planen" }),
    );
    expect(html).toContain('aria-disabled="true"');
    expect(html).toContain(`aria-description="${reason}"`);
    expect(html).toContain(`title="${reason}"`);
    expect(html).not.toContain('disabled=""');
  });

  it("leave a button without a lock as it is", () => {
    const html = renderToStaticMarkup(
      createElement(Button, { variant: "secondary", children: "Planen" }),
    );
    expect(html).not.toContain("aria-disabled");
    expect(html).not.toContain("aria-description");
  });

  it("are named in all six languages, starting with 'still loading'", () => {
    for (const [lang, start] of [
      ["de", "Lädt noch"],
      ["en", "Still loading"],
      ["es", "Aún cargando"],
      ["zh-Hans", "仍在加载"],
      ["hi", "अभी लोड हो रहा है"],
      ["ar", "لا يزال التحميل جاريًا"],
    ] as const) {
      setLanguage(lang);
      expect(t("startDialog.lockedWork").startsWith(start)).toBe(true);
      expect(t("startDialog.lockedRelease").startsWith(start)).toBe(true);
    }
  });
});
