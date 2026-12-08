// Views fill the window they get (#757): no stylesheet caps a view, sheet or panel at a fixed width
// that a large screen outgrows (the overview used to sit in an 880 px column, the help center in an
// 860 px card). Reading text keeps `--measure` instead; small caps on single controls are fine.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const src = fileURLToPath(new URL("..", import.meta.url));

/** Widths from here on are layout widths, not the size of a control or a popover. */
const LAYOUT_PX = 600;

/** Caps that stay on purpose, with the reason. */
const ALLOWED: Readonly<Record<string, string>> = {
  // The onboarding wizard is a centred reading column of steps, not a working view.
  "views/onboarding/Onboarding.css: max-inline-size: 60rem;": "wizard",
  // Assistant messages and the /doctor card in the chat log: a reading measure.
  "views/dashboard/ChatView.css: max-width: 44rem;": "chat reading measure",
  // "Issues hinzufügen" is a modal sheet over the view (#1439), as wide as its rows of facts need.
  "views/dashboard/ReleaseAddDialog.css: width: min(720px, calc(100% - 2 * var(--space-4)));":
    "modal sheet",
  // The reference document editor is a modal sheet over the memory page, wide enough for a
  // pasted document.
  "views/memory/Memory.css: width: min(720px, calc(100% - 2 * var(--space-4)));": "modal sheet",
  // "Neue Aufgabe" is a modal sheet (#1459): wide enough for a screenshot beside the text.
  "views/overview/NewTaskDialog.css: width: min(600px, calc(100% - 2 * var(--space-4)));":
    "modal sheet",
  // The interview of a new task (#2062) is a modal sheet over the new-task dialog, wide enough
  // for its four footer actions in one row.
  "views/overview/IdeaInterview.css: width: min(680px, calc(100% - 2 * var(--space-4)));":
    "modal sheet",
  // The file browser (#2057) is a modal sheet: a folder beside a text file at a readable width.
  "views/files/FileBrowser.css: width: min(1100px, calc(100% - 2 * var(--space-4)));":
    "modal sheet",
  // The annotation editor (#1857) is a modal sheet sized for a screenshot at a readable scale.
  "ui/annotate/AnnotateDialog.css: width: min(1100px, calc(100% - 2 * var(--space-4)));":
    "modal sheet",
  // The reply to an external reporter is a modal sheet over the issue sheet (#1853).
  "views/overview/ReplyDialog.css: width: min(640px, calc(100% - 2 * var(--space-4)));":
    "modal sheet",
};

function stylesheets(): string[] {
  return readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".css"))
    .map((file) => relative(src, join(src, file)).split("\\").join("/"));
}

/** Declarations only: comments and the conditions of @media / @container rules are dropped. */
function declarations(file: string): string[] {
  return readFileSync(join(src, file), "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => !line.startsWith("@"));
}

/** Pixels of every fixed length in a `max-width` / `max-inline-size` / `width` declaration. */
function fixedWidths(line: string): number[] {
  const decl = /^(?:max-width|max-inline-size|width|inline-size)\s*:(.*)$/.exec(line);
  if (decl === null) return [];
  const value = decl[1] ?? "";
  return [...value.matchAll(/(\d+(?:\.\d+)?)(px|rem)\b/g)].map(
    ([, n, unit]) => Number(n) * (unit === "rem" ? 16 : 1),
  );
}

describe("large windows (#757)", () => {
  it("finds the stylesheets", () => {
    expect(stylesheets()).toContain("views/overview/OverviewView.css");
  });

  it("caps no view at a fixed layout width", () => {
    const hits = stylesheets().flatMap((file) =>
      declarations(file)
        .filter((line) => fixedWidths(line).some((px) => px >= LAYOUT_PX))
        .map((line) => `${file}: ${line}`)
        .filter((hit) => !(hit in ALLOWED)),
    );
    expect(hits).toEqual([]);
  });

  it("detects a cap like the old overview column", () => {
    expect(fixedWidths("max-width: 880px;")).toEqual([880]);
    expect(fixedWidths("width: min(860px, calc(100% - 48px));")).toEqual([860, 48]);
    expect(fixedWidths("max-inline-size: var(--measure);")).toEqual([]);
  });
});
