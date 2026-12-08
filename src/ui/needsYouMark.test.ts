// "Needs you" has one mark (#919): the magenta disc with "?" in NeedsYouMark.tsx. The header, the
// status summary, the sidebar and the repository list render that component, so the shape cannot
// drift into a plain dot again. The overview keeps statistics only (#933) and shows no mark. The account hint never sits above a view's work (#919).
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../..", import.meta.url));
const read = (path: string) => readFileSync(join(root, path), "utf8");

const SOURCES = readdirSync(join(root, "src"), { recursive: true, encoding: "utf8" })
  .map((name) => join("src", name).replaceAll("\\", "/"))
  .filter((name) => /\.tsx?$/.test(name) && !name.includes(".test."));

describe("needs-you mark (#919)", () => {
  it("draws the question-mark disc only in NeedsYouMark", () => {
    const path = "M4.4 4.6a1.6 1.6 0 1 1 2.3 1.4";
    const owners = SOURCES.filter((file) => read(file).includes(path));
    expect(owners).toEqual(["src/ui/NeedsYouMark.tsx"]);
  });

  it.each([
    "src/ui/Header.tsx",
    "src/views/status/StatusOverview.tsx",
    "src/views/sidebar/RepoSidebar.tsx",
    "src/views/dashboard/OrchestratorView.tsx",
  ])("%s shows the shared mark", (file) => {
    expect(read(file)).toContain("<NeedsYouMark");
  });

  it("no style paints a 'needs' dot in magenta any more", () => {
    expect(read("src/ui/Header.css")).not.toMatch(/--needs \.header__overall-dot/);
    expect(read("src/views/status/StatusOverview.css")).not.toMatch(
      /--needs \.status__summary-dot/,
    );
  });

  // The other overall states read without colour too (#1064): each has its own shape, and the
  // pill keeps its outline and shape under forced colours.
  it("gives every overall state its own shape, also under forced colours", () => {
    const header = read("src/ui/Header.tsx");
    expect(header).toMatch(/OVERALL_ICON = \{ ok: "check", halted: "stop", paused: "pause" \}/);
    expect(header).not.toContain("header__overall-dot");
    const css = read("src/ui/Header.css");
    const forced = css.slice(css.indexOf("@media (forced-colors: active)"));
    expect(forced).toContain(".header__overall-icon");
  });
});

describe("orchestrator account hint (#919)", () => {
  it("is no banner above the views", () => {
    const shell = read("src/views/shell/Shell.tsx");
    const stage = shell.indexOf('className="shell__stage"');
    const column = shell.lastIndexOf('className="shell__column"', stage);
    expect(column).toBeGreaterThan(-1);
    expect(shell.slice(column, stage)).not.toMatch(/WorkerHint/);
  });

  it("has a quiet footer entry and its line with 'Not now' in the settings", () => {
    expect(read("src/views/shell/Shell.tsx")).toContain("<WorkerHintEntry");
    expect(read("src/views/workerAccount/WorkerAccountSection.tsx")).toContain("<WorkerHintLine");
  });
});

describe("banners above the view (#1073)", () => {
  it("share one area that gives way in a short window", () => {
    const shell = read("src/views/shell/Shell.tsx");
    const banners = shell.indexOf('className="shell__banners"');
    const stage = shell.indexOf('className="shell__stage"');
    expect(banners).toBeGreaterThan(-1);
    for (const banner of ["<HaltBanner", "<SyncErrors"]) {
      const at = shell.indexOf(banner);
      expect(at).toBeGreaterThan(banners);
      expect(at).toBeLessThan(stage);
    }
    const css = read("src/views/shell/Shell.css");
    const area = css.slice(css.indexOf(".shell__banners {"));
    expect(area.slice(0, area.indexOf("}"))).toMatch(/flex: 0 1 auto;[\s\S]*overflow-y: auto;/);
    const view = css.slice(css.indexOf(".shell__stage {"));
    expect(view.slice(0, view.indexOf("}"))).toContain("min-height: 120px;");
  });

  // #1366: above the view the prompts took a fixed height, the board shrank to nothing at 640x480
  // and their buttons lay below the window edge at 400x320. In the scrolling panel they scroll
  // away with the view, and a focused button scrolls into view.
  it("leaves the support ask and the weekly review to the scrolling panel", () => {
    const shell = read("src/views/shell/Shell.tsx");
    const panel = shell.indexOf('className="shell__panel"');
    const prompts = shell.indexOf('className="shell__prompts"');
    const content = shell.indexOf('className="shell__content"');
    expect(panel).toBeGreaterThan(shell.indexOf('className="shell__stage"'));
    expect(prompts).toBeGreaterThan(panel);
    expect(content).toBeGreaterThan(prompts);
    for (const prompt of ["<SupportAsk", "<WeeklyReview"]) {
      const at = shell.indexOf(prompt);
      expect(at).toBeGreaterThan(prompts);
      expect(at).toBeLessThan(content);
    }
    const css = read("src/views/shell/Shell.css");
    const rule = css.slice(css.indexOf(".shell__panel {"));
    expect(rule.slice(0, rule.indexOf("}"))).toContain("overflow-y: auto;");
  });
});
