// Repository sidebar rows at small sizes (#1162, Windows matrix): a group name ends in an ellipsis
// in a narrow sidebar and must show whole on hover; the row menu must stay where it was placed.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const source = readFileSync(join(root, "src/views/sidebar/RepoSidebar.tsx"), "utf8");

describe("group row tooltip", () => {
  it("carries the group's full name", () => {
    const at = source.indexOf('} else if (row.kind === "group") {\n    display = row.name;');
    expect(at).toBeGreaterThan(-1);
    const branch = source.slice(at, source.indexOf("} else if", at + 10));
    expect(branch).toMatch(/tooltip = row\.name;/);
  });

  it("puts the tooltip on the row's line", () => {
    expect(source).toMatch(/className=\{`repo-row__line[\s\S]{0,600}?title=\{tooltip\}/);
  });
});

describe("repo context menu focus", () => {
  it("focuses its first item without scrolling the list", () => {
    // The focus runs before the menu's placement is applied; a scrolling focus moved the list
    // back to its start and the placed menu under the status bar (#1162, 400 x 320).
    expect(source).toMatch(
      /Focus the first item once[\s\S]{0,700}?\.focus\(\{ preventScroll: true \}\);\n {2}\}, \[\]\);/,
    );
  });
});

// WCAG 1.4.13 (#1111): the hover tools (switch, star, actions) cut a repo's name short while they
// show; hovering names the repo whole, and Escape dismisses them until the pointer leaves.
const css = readFileSync(join(root, "src/views/sidebar/RepoSidebar.css"), "utf8");

describe("repo row hover tools", () => {
  it("name the repo whole on hover", () => {
    expect(source).toMatch(/tooltip = \[row\.repo\.fullName, \.\.\.extra\]\.join\(" · "\);/);
  });

  it("go away on Escape until the pointer and focus leave the line", () => {
    expect(source).toMatch(/if \(e\.key !== "Escape"\) return;\n\s+setToolsAway\(true\);/);
    expect(source).toMatch(
      /className=\{`repo-row__line[\s\S]{0,800}?data-tools-away=\{toolsAway \|\| undefined\}/,
    );
    expect(source).toMatch(
      /onPointerLeave=\{\(\) => \{\n\s+setPointerIn\(false\);\n\s+if \(!focusIn\) setToolsAway\(false\);/,
    );
    expect(source).toMatch(/setFocusIn\(false\);\n\s+if \(!pointerIn\) setToolsAway\(false\);/);
  });

  it("hide every tool while dismissed", () => {
    const hidden = ":is(:not(:hover, :focus-within), [data-tools-away])";
    for (const tool of [
      '.repo-row__star:not([aria-pressed="true"])',
      '.repo-row__more:not([aria-expanded="true"])',
      ".repo-row__switch",
    ]) {
      expect(css.replace(/\s+/g, " ")).toContain(`.repo-row__line${hidden} > ${tool}`);
    }
    expect(css).not.toMatch(/\.repo-row__line:not\(:hover, :focus-within\) >/);
  });
});

describe("hiding a repo (#1356)", () => {
  const hide = source.slice(source.indexOf("const toggleHide = useCallback("));
  const body = hide.slice(0, hide.indexOf("\n  );\n"));

  it("confirms it in the visible toast with a way back", () => {
    expect(body).toMatch(
      /announceRepoNote\(t\("overview\.hiddenNote", \{ name \}\), \(\) => \{[\s\S]*?showAgain\(p, key\)[\s\S]*?focusRow\(`r:\$\{key\}`\);/,
    );
  });

  it("counts the hidden repos on the filter button", () => {
    const toggle = source.slice(source.indexOf('className="repo-sidebar__disclosure"'));
    const button = toggle.slice(0, toggle.indexOf("</button>"));
    expect(button).toMatch(/tp\("overview\.hiddenCount", prefs\.hidden\.length\)/);
  });
});

describe("repository precedence in sidebar and context menus (#2364)", () => {
  it("shows arrows only for high and low precedence with explanatory tooltips", () => {
    expect(source).toContain('row.kind === "repo" && weight !== "normal"');
    expect(source).toContain('weight === "high" ? "weight.tipHigh" : "weight.tipLow"');
    expect(source).toContain('weight === "high" ? "arrowUp" : "arrowDown"');
  });

  it("renders marked radio items in repo menus and mixed state in group menus", () => {
    expect(source).toContain(
      'weight === "mixed" ? t("weight.menuSectionMixed") : t("weight.title")',
    );
    expect(source).toContain('tp("weight.menuGroupHint", groupRepoCount)');
    expect(source).toContain('role: "menuitemradio"');
    expect(source).toContain(
      'aria-checked={role === "menuitemradio" ? item.checked === true : undefined}',
    );
  });
});
