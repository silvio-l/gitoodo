import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { HelpConfig } from "../../core/buildConfig";
import {
  CONTACT,
  entryById,
  EXTERNAL_MARK,
  HELP_LABELS,
  helpMenu,
  moveFocus,
  nativeHelpMenu,
  SLICES,
  type Slices,
} from "./model";

const BASE: HelpConfig = {
  publicRepo: false,
  projectUrl: "https://forge.example/team/app",
  docsUrl: "",
  changelogUrl: "",
};
const ALL: Slices = { shortcuts: true, feedback: true, updates: true };

function ids(store: boolean, config: Partial<HelpConfig> = {}, slices: Slices = SLICES) {
  return helpMenu({ store, config: { ...BASE, ...config }, slices }).map((group) => [
    group.id,
    group.entries.map((entry) => entry.id),
  ]);
}

function urlOf(id: string, config: Partial<HelpConfig>): string | undefined {
  const entries = helpMenu({
    store: false,
    config: { ...BASE, ...config },
    slices: SLICES,
  }).flatMap((group) => group.entries);
  const entry = entries.find((e) => e.id === id);
  return entry?.kind === "link" ? entry.url : undefined;
}

describe("helpMenu", () => {
  it("shows only built slices, the fixed contact links and restart by default", () => {
    expect(ids(false)).toEqual([
      ["start", ["center", "shortcuts"]],
      ["learn", ["feedback", "onboarding", "tour"]],
      ["contact", ["contactGithub", "contactX"]],
      ["update", ["updates"]],
      ["app", ["about", "restart"]],
    ]);
    expect(urlOf("contactGithub", {})).toBe(CONTACT.github);
    expect(urlOf("contactX", {})).toBe(CONTACT.x);
  });

  it("orders all groups when everything is built and configured", () => {
    const config = {
      publicRepo: true,
      docsUrl: "https://docs.example",
      changelogUrl: "https://docs.example/changes",
    };
    expect(ids(false, config, ALL)).toEqual([
      ["start", ["center", "shortcuts"]],
      ["learn", ["feedback", "onboarding", "tour", "docs", "changelog"]],
      ["contact", ["contactGithub", "contactX", "repo", "reportBug"]],
      ["update", ["updates"]],
      ["app", ["about", "restart"]],
    ]);
  });

  it("never offers the update check in store builds", () => {
    expect(ids(true, {}, ALL).flatMap(([, e]) => e)).not.toContain("updates");
    expect(ids(false, {}, ALL).flatMap(([, e]) => e)).toContain("updates");
  });

  it("shows the repo and the public bug report only for a public repo", () => {
    expect(urlOf("repo", {})).toBeUndefined();
    expect(urlOf("reportBug", {})).toBeUndefined();
    expect(urlOf("repo", { publicRepo: true })).toBe(BASE.projectUrl);
    expect(urlOf("reportBug", { publicRepo: true, projectUrl: "https://f.example/a/" })).toBe(
      "https://f.example/a/issues/new",
    );
    expect(urlOf("repo", { publicRepo: true, projectUrl: "" })).toBeUndefined();
    expect(urlOf("reportBug", { publicRepo: true, projectUrl: "" })).toBeUndefined();
  });

  it("hides docs and changelog without a configured URL", () => {
    expect(urlOf("docs", { docsUrl: "https://d.example" })).toBe("https://d.example");
    expect(urlOf("changelog", { changelogUrl: "https://c.example" })).toBe("https://c.example");
    expect(urlOf("docs", {})).toBeUndefined();
    expect(urlOf("changelog", {})).toBeUndefined();
  });
});

describe("About entry", () => {
  it("is in every build, as an action that stays in the app", () => {
    for (const store of [false, true]) {
      const groups = helpMenu({ store, config: BASE, slices: SLICES });
      expect(entryById(groups, "about")).toEqual({ kind: "action", id: "about" });
    }
    expect(HELP_LABELS.about).toBe("about.title");
  });
});

describe("moveFocus", () => {
  it("wraps arrows and jumps with Home and End", () => {
    expect(moveFocus("ArrowDown", 2, 3)).toBe(0);
    expect(moveFocus("ArrowUp", 0, 3)).toBe(2);
    expect(moveFocus("Home", 2, 3)).toBe(0);
    expect(moveFocus("End", 0, 3)).toBe(2);
    expect(moveFocus("a", 0, 3)).toBeNull();
    expect(moveFocus("ArrowDown", 0, 0)).toBeNull();
  });
});

describe("one help definition for every place (#212)", () => {
  // Every build kind, repo visibility, configured URL and slice combination.
  const variants = [false, true].flatMap((store) =>
    [false, true].flatMap((publicRepo) =>
      ["", "https://docs.example"].flatMap((docsUrl) =>
        [SLICES, ALL, { shortcuts: false, feedback: false, updates: false }].map((slices) => ({
          store,
          config: { ...BASE, publicRepo, docsUrl, changelogUrl: docsUrl },
          slices,
        })),
      ),
    ),
  );

  it("the native Help menu shows the same entries, groups and order as the menu and settings", () => {
    for (const input of variants) {
      const groups = helpMenu(input);
      const native = nativeHelpMenu("Help", groups, (id) => HELP_LABELS[id]);
      expect(native.groups.map((group) => group.map((item) => item.id))).toEqual(
        groups.map((group) => group.entries.map((entry) => entry.id)),
      );
      // A click on any native item runs exactly the entry the other places show.
      for (const entry of groups.flatMap((group) => group.entries)) {
        expect(entryById(groups, entry.id)).toBe(entry);
      }
    }
  });

  it("marks only links as opening in the browser", () => {
    const groups = helpMenu({
      store: false,
      config: { ...BASE, docsUrl: "https://d" },
      slices: SLICES,
    });
    const labels = nativeHelpMenu("Help", groups, (id) => id).groups.flat();
    expect(labels.find((item) => item.id === "docs")?.label).toBe(`docs${EXTERNAL_MARK}`);
    expect(labels.find((item) => item.id === "restart")?.label).toBe("restart");
  });

  it("ignores clicks on entries this build no longer shows", () => {
    const groups = helpMenu({ store: true, config: BASE, slices: SLICES });
    expect(entryById(groups, "updates")).toBeUndefined();
  });
});

describe("help menu focus (#1055)", () => {
  const css = readFileSync(new URL("./HelpMenu.css", import.meta.url), "utf8").replace(
    /\/\*[\s\S]*?\*\//g,
    "",
  );
  const body = (selector: string) => {
    const at = css.indexOf(`${selector} {`);
    expect(at, selector).toBeGreaterThan(-1);
    return css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
  };

  it("draws the app focus ring on keyboard focus and keeps the tint for hover", () => {
    // The ring colour holds 3:1 on the menu ground in every theme (src/ui/contrast.test.ts).
    expect(body(".help__item:focus-visible")).toMatch(/outline:\s*var\(--focus-ring\)/);
    expect(body(".help__item:focus-visible")).not.toMatch(/transparent|--color-hover/);
    expect(body(".help__item:hover")).toMatch(/background:\s*var\(--color-hover\)/);
  });
});
