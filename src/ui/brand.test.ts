// The brand has one source in the app (#741): the path data in logoPaths.ts, taken from the logo
// files in assets/brand, and the components in Logo.tsx. Everything else renders the mark, the
// lockup and the empty tray through those components, so glyphs, proportions, spacing and theme
// colours cannot drift in a copy.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { BARS, CHECK, LOCKUP_VIEWBOX, LOGO_VIEWBOX, TRAY, WORD_GIT, WORD_OODO } from "./logoPaths";

const root = fileURLToPath(new URL("../..", import.meta.url));

function files(dir: string, keep: (name: string) => boolean): string[] {
  return readdirSync(join(root, dir), { recursive: true, encoding: "utf8" })
    .map((name) => join(dir, name).replaceAll("\\", "/"))
    .filter(keep);
}

const SOURCES = files("src", (name) => /\.(tsx?|css|html)$/.test(name) && !name.includes(".test."));

/** Path data and viewBox of an SVG file in assets/brand. */
function brandFile(name: string): { viewBox: string; paths: string[] } {
  const svg = readFileSync(join(root, "assets/brand", name), "utf8");
  return {
    viewBox: /viewBox="([^"]+)"/.exec(svg)?.[1] ?? "",
    paths: [...svg.matchAll(/ d="([^"]+)"/g)].map((match) => match[1] ?? ""),
  };
}

describe("brand source", () => {
  it("logoPaths.ts carries the mark and the wordmark of assets/brand unchanged", () => {
    const mark = brandFile("gitoodo-mark.svg");
    const word = brandFile("gitoodo-wordmark.svg");
    expect(LOGO_VIEWBOX).toBe(mark.viewBox);
    expect([TRAY, BARS, CHECK]).toEqual(mark.paths);
    expect([WORD_GIT, WORD_OODO]).toEqual(word.paths);
  });

  it("the lockup frame spans the mark and the wordmark in the master coordinates", () => {
    const [mx = 0, my = 0, , mh = 0] = brandFile("gitoodo-mark.svg").viewBox.split(" ").map(Number);
    const [wx = 0, , ww = 0] = brandFile("gitoodo-wordmark.svg").viewBox.split(" ").map(Number);
    const [lx = 0, ly = 0, lw = 0, lh = 0] = LOCKUP_VIEWBOX.split(" ").map(Number);
    expect([lx, ly, lh]).toEqual([mx, my, mh]);
    expect(lx + lw).toBeCloseTo(wx + ww, 1);
  });
});

describe("brand rendering", () => {
  it("only Logo.tsx reads the brand path data", () => {
    const readers = SOURCES.filter((name) =>
      /from\s+["'][./]*(?:ui\/)?logoPaths["']/.test(readFileSync(join(root, name), "utf8")),
    );
    expect(readers).toEqual(["src/ui/Logo.tsx"]);
  });

  it("no component carries a copy of the brand paths", () => {
    const fingerprints = [TRAY, BARS, CHECK, WORD_GIT, WORD_OODO].map((d) => d.slice(0, 40));
    const copies = SOURCES.filter(
      (name) =>
        name !== "src/ui/logoPaths.ts" &&
        fingerprints.some((print) => readFileSync(join(root, name), "utf8").includes(print)),
    );
    expect(copies).toEqual([]);
  });

  it("no brand picture is copied into src/ or public/", () => {
    const pictures = [
      ...files("src", (name) => /\.(svg|png|ico|icns|webp)$/.test(name)),
      ...(() => {
        try {
          return files("public", () => true);
        } catch {
          return [];
        }
      })(),
    ];
    // Third-party marks (support platforms) are fine; anything named after the app or a logo is not.
    expect(pictures.filter((name) => /gitoodo|logo|icon|wordmark|lockup|tray/i.test(name))).toEqual(
      [],
    );
  });

  it("no header shows the name as live text in place of the lockup", () => {
    const headers = SOURCES.filter((name) => name.endsWith(".tsx")).filter((name) =>
      /<(header|h1)\b[\s\S]{0,400}?>\s*Gitoodo\s*</.test(readFileSync(join(root, name), "utf8")),
    );
    expect(headers).toEqual([]);
  });

  it("the mark alone never stands beside the name: that is what the lockup is for", () => {
    // `LogoMark` is the icon only (onboarding art). Next to the
    // name it would be an incomplete wordmark; DESIGN.md, Brand.
    const beside = SOURCES.filter((name) => name.endsWith(".tsx")).filter((name) =>
      /<LogoMark\b[^>]*\/>[\s\S]{0,240}?(?:>\s*Gitoodo\s*<|\{\s*["'`]Gitoodo["'`]\s*\}|appName)/.test(
        readFileSync(join(root, name), "utf8"),
      ),
    );
    expect(beside).toEqual([]);
  });

  it("the header draws the full lockup as the button to the start page", () => {
    const header = readFileSync(join(root, "src/ui/Header.tsx"), "utf8");
    // The whole wordmark, never the mark with the name as text; the button carries the name
    // ("Gitoodo, zum Überblick"), so the lockup inside is decorative (DESIGN.md, Brand: accessible
    // name).
    expect(header).toMatch(
      /<button\b[^>]*aria-label=\{home\.label\}[^>]*>\s*<Lockup height=\{22\} \/>\s*<\/button>/,
    );
    const shell = readFileSync(join(root, "src/views/shell/Shell.tsx"), "utf8");
    expect(shell).toMatch(/label: t\("shell\.home"\)/);
  });

  it("the header shows the same lockup on every view, never the mark with a view title", () => {
    // Choosing a repository or a page must not change the top of the window: no `brand` switch,
    // no title prop, no mark-only variant.
    const header = readFileSync(join(root, "src/ui/Header.tsx"), "utf8");
    expect(header).not.toMatch(/LogoMark/);
    expect(header).not.toMatch(/\b(?:brand|title)\??:\s*(?:boolean|string)/);
    expect(header.match(/<Lockup\b/g)).toHaveLength(1);
    const shell = readFileSync(join(root, "src/views/shell/Shell.tsx"), "utf8");
    expect(shell).not.toMatch(/<Header\b[^>]*\b(?:brand|title)=/);
  });
});
