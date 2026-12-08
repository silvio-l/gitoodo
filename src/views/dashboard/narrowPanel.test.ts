// A large window with a sidebar dragged wide leaves the page a narrow column (#1162): the views
// must follow the column's own width, not only the window's size class.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

function read(path: string): string {
  return readFileSync(fileURLToPath(new URL(path, import.meta.url)), "utf8");
}

const uncomment = (text: string) => text.replace(/\/\*[\s\S]*?\*\//g, "");

describe("views beside a wide sidebar", () => {
  it("measures the sessions' 45rem query on their parent, not on themselves", () => {
    const css = uncomment(read("../overview/RepoSessions.css"));
    expect(css).toMatch(/:has\(>\s*\.repo-sessions\)\s*\{\s*container-type:\s*inline-size;/);
    expect(css).toMatch(/@container \(max-width: 45rem\)/);
  });

  it("gives the release item's title the first line of a narrow tree", () => {
    const css = uncomment(read("ReleaseView.css"));
    const blocks = [
      ...css.matchAll(/@container release-tree \(max-width: 35rem\) \{([\s\S]*?)\n\}/g),
    ];
    const block = blocks.map((m) => m[1] ?? "").find((b) => b.includes("opacity: 1"));
    expect(block).toBeDefined();
    expect(block).toMatch(/\.release-row--item > \.release-row__main \{\s*grid-column: 3 \/ -1;/);
    expect(block).toMatch(/\.release-row--item \.share-actions \{\s*grid-row: 2;/);
    expect(block).toMatch(
      /\.release-row--item \.release-reason \{\s*grid-row: 2;\s*grid-column: 2 \/ 4;/,
    );
  });

  it("wraps a question row's shown actions before the title drops under 20rem", () => {
    const css = uncomment(read("../questions/QuestionsView.css"));
    expect(css).toMatch(/\.question-item \{[^}]*flex-wrap: wrap;/);
    expect(css).toMatch(/\.question-item > \.question-row \{[^}]*min-width: min\(100%, 20rem\);/);
  });

  it("keeps a board repository's state chip whole", () => {
    const css = uncomment(read("OrchestratorView.css"));
    expect(css).toMatch(/\.board-repo__head > \.chip \{[^}]*max-width: 100%;/);
  });

  it("wraps a board repository's state chip where even a whole line is too narrow (#1112)", () => {
    const css = uncomment(read("OrchestratorView.css"));
    expect(css).toMatch(/\.board-repo__head > \.chip \{[^}]*white-space: normal;/);
    expect(css).toMatch(/\.board-item__title \{[^}]*line-clamp: 2;/);
  });
});
