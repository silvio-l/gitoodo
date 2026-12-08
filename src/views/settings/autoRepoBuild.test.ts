import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LANGS, tIn } from "../../i18n";
import { handlers } from "../../platform/browser";
import { AutoCleanup } from "./StoragePage";

function render(repoBuild: boolean | null, trees: boolean | null = false): string {
  return renderToStaticMarkup(
    createElement(AutoCleanup, {
      auto: null,
      loaded: true,
      now: 0,
      quiet: false,
      trees,
      onTrees: () => undefined,
      repoBuild,
      onRepoBuild: () => undefined,
      disk: null,
      budget: null,
    }),
  );
}

/** The `<input>` of the switch with `testId`, or "" when it is not there. */
function input(html: string, testId: string): string {
  return new RegExp(`<input[^>]*data-testid="${testId}"[^>]*>`).exec(html)?.[0] ?? "";
}

describe("Settings › Storage: the repositories' build output when space is short (#1804)", () => {
  it("is a switch of its own under the automatic cleanup, on until the user switches it off", () => {
    const off = input(render(false), "settings-storage-auto-repo-build");
    expect(off).toContain('role="switch"');
    expect(off).not.toContain("checked");
    expect(input(render(true), "settings-storage-auto-repo-build")).toContain('checked=""');
    // Says what it covers and that it never touches unsaved work.
    expect(render(false)).toContain("settings-storage-auto-repo-build-hint");
  });

  it("shows only once read, also when the worktree switch is unknown", () => {
    expect(input(render(null), "settings-storage-auto-repo-build")).toBe("");
    const alone = render(true, null);
    expect(input(alone, "settings-storage-auto-repo-build")).not.toBe("");
    expect(input(alone, "settings-storage-auto-trees")).toBe("");
  });

  it("has its words in every language", () => {
    for (const lang of LANGS) {
      expect(tIn(lang, "storage.autoRepoBuild"), lang).not.toBe("storage.autoRepoBuild");
      // Names the 15 minutes that protect a running build, and the order.
      expect(tIn(lang, "storage.autoRepoBuildHint"), lang).toMatch(/15/);
      expect(tIn(lang, "storage.autoRepoBuildHint"), lang).toContain("node_modules");
      expect(tIn(lang, "storage.autoHint"), lang).toMatch(/15/);
    }
  });

  it("is on in the browser demo until switched off, and stays as set", () => {
    const read = handlers["autoclean_repo_build_when_short"];
    const set = handlers["autoclean_set_repo_build_when_short"];
    if (read === undefined || set === undefined) throw new Error("no demo handler");
    expect(read({})).toBe(true);
    set({ on: false });
    expect(read({})).toBe(false);
    set({ on: true });
    expect(read({})).toBe(true);
  });
});
