// The repository view's toolbar (#2368): three actions visible, the rest under one "More" menu
// (the shared menu button of the release tree), "Draft a reply" here and no longer on the
// overview, one row that does not wrap.
import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import { MenuButton } from "../dashboard/ReleaseMenu";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const page = read("./RepoView.tsx");
const head = page.slice(page.indexOf('data-testid="repo-head"'), page.indexOf("</header>"));

describe("the repository view's toolbar", () => {
  it("shows settings, 'Draft a reply' and 'New task', in this order, and 'More'", () => {
    const order = ['"repo-settings"', '"repo-inquiry"', '"repo-more"', '"repo-task-new"'].map(
      (id) => head.indexOf(id),
    );
    expect(order.every((at) => at > 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
    expect(head.match(/<Button\b/g)).toHaveLength(3);
    expect(head).toContain("<MenuButton");
  });

  it("opens the reply dialog with this repository", () => {
    expect(head).toContain("openInquiry(repoKey)");
  });

  it("keeps every other action reachable under 'More'", () => {
    const start = page.indexOf("const moreEntries");
    const entries = page.slice(start, page.indexOf("return (", start));
    const keys = [...entries.matchAll(/key: "([a-z]+)"/g)].map((m) => m[1]);
    expect(keys).toEqual(["bug", "files", "instruct"]);
    expect(entries).toContain('setNewTask("bug")');
    expect(entries).toContain("setFilesRepo(repoKey)");
    expect(entries).toContain("setInstructionRepo(repoKey)");
  });

  it("keeps one row and drops the secondary labels on a narrow page, not their names", () => {
    const css = read("./RepoView.css");
    const actions = css.slice(css.indexOf(".repo-view__head-actions {"));
    expect(actions.slice(0, actions.indexOf("}"))).toContain("flex-wrap: nowrap");
    expect(css).toMatch(/@container overview \(max-width: [\d.]+rem\)\s*{\s*\.repo-view__action/);
    expect(css).toContain("clip-path: inset(50%)");
  });

  it("is no longer on the overview", () => {
    const overview = read("./OverviewView.tsx");
    expect(overview).not.toContain("openInquiry");
    expect(overview).not.toContain("overview-inquiry");
  });
});

describe("the 'More' menu button", () => {
  it("says it opens a menu and names the repository", () => {
    setLanguage("de");
    const out = renderToStaticMarkup(
      createElement(MenuButton, {
        entries: [{ key: "bug", label: "Fehler melden", icon: "bug", action: () => undefined }],
        testId: "repo-more",
        buttonClass: "button button--secondary",
        buttonLabel: "Mehr für acme/web",
        children: "Mehr",
      }),
    );
    expect(out).toContain('aria-haspopup="menu"');
    expect(out).toContain('aria-expanded="false"');
    expect(out).toContain('aria-label="Mehr für acme/web"');
    // Closed until opened: the entries render only then.
    expect(out).not.toContain('role="menu"');
  });

  it("closes on Escape and gives the focus back to its button", () => {
    const menu = read("../dashboard/ReleaseMenu.tsx");
    const start = menu.indexOf("const onMenuKey");
    const keys = menu.slice(start, menu.indexOf("return (", start));
    expect(keys).toMatch(/event\.key === "Escape"[\s\S]*?close\(true\)/);
    expect(menu).toContain('role="menuitem"');
  });
});
