// Sheets that reach the window's top left must leave room for the macOS window buttons (#337):
// with the overlay title bar (tokens.css) they otherwise cover the sheet's title.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const src = fileURLToPath(new URL("..", import.meta.url));

/** Each sheet that fills the window (or its left side) and the rule that reserves the inset. */
const SHEETS: readonly (readonly [file: string, selector: string])[] = [
  ["views/status/StatusOverview.css", ".status__header"],
  ["views/shortcuts/ShortcutSheet.css", ".shortcuts__header"],
  ["views/feedback/FeedbackDialog.css", ".feedback__header"],
  ["views/dashboard/BoardSheet.css", ".board-sheet__body"],
  ["views/onboarding/Onboarding.css", ".onboarding__bar"],
  ["ui/Header.css", ".header"],
];

function rules(file: string, selector: string): string {
  const text = readFileSync(join(src, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const found: string[] = [];
  const pattern = /([^{}]+)\{([^{}]*)\}/g;
  for (let match = pattern.exec(text); match !== null; match = pattern.exec(text)) {
    const head = match[1] ?? "";
    if (head.split(",").some((part) => part.trim().endsWith(selector))) found.push(match[2] ?? "");
  }
  return found.join("\n");
}

describe("full-window sheets and the macOS window buttons", () => {
  it.each(SHEETS)("%s reserves the title bar for %s", (file, selector) => {
    expect(rules(file, selector)).toMatch(/var\(--titlebar-(inset|height)\)/);
  });
});

/** Centred dialogs that may grow as tall as the window, each with the rule that caps them. */
const DIALOGS: readonly (readonly [file: string, selector: string])[] = [
  ["views/dashboard/LabelDialog.css", ".label-dialog"],
  ["views/overview/NewTaskDialog.css", ".label-dialog.task-dialog"],
  ["views/overview/ReplyDialog.css", ".reply-dialog"],
  ["views/overview/RepoInstructionDialog.css", ".repo-instruction"],
  [
    "views/dashboard/ReleaseAddDialog.css",
    ".label-dialog.release-dialog--wide:has(.release-pick)[open]",
  ],
  ["views/settings/ReplaceTokenDialog.css", ".replace-token"],
];

/** The annotation editor is a layer that a flex box centres (#1857): capped, not inset. */
const LAYERS: readonly (readonly [file: string, selector: string])[] = [
  ["ui/annotate/AnnotateDialog.css", ".annotate"],
];

// As tall as the window allowed, a dialog reached under the window buttons, which covered its
// top left corner (#1598): the cap keeps the title bar's height clear above and below, and the
// modal's area is inset by as much, since WebKit did not centre the capped dialog.
describe("centred dialogs and the macOS window buttons", () => {
  it("the dialog cap keeps the title bar clear", () => {
    const root = rules("ui/tokens.css", ":root");
    expect(root).toMatch(
      /--dialog-inset-block:\s*max\(var\(--space-4\), var\(--titlebar-height\)\)/,
    );
    expect(root).toMatch(
      /--dialog-max-height:\s*calc\(100dvh - 2 \* var\(--dialog-inset-block\)\)/,
    );
  });

  it.each(DIALOGS)("%s caps and insets %s", (file, selector) => {
    const body = rules(file, selector);
    expect(body).toMatch(/max-height:\s*var\(--dialog-max-height\)/);
    expect(body).toMatch(/inset-block:\s*var\(--dialog-inset-block\)/);
    expect(body).not.toMatch(/max-height:\s*calc\(100d?vh/);
  });

  it.each(LAYERS)("%s caps %s with the shared height", (file, selector) => {
    const body = rules(file, selector);
    expect(body).toMatch(/max-height:\s*var\(--dialog-max-height\)/);
    expect(body).not.toMatch(/inset-block/);
  });
});
