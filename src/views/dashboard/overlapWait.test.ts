import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { IssueModel, RepoModel } from "../../core/types";
import { LANGS, setLanguage } from "../../i18n";
import { boardItemHint, overlapWaitHint } from "./overlapWait";
import { repoQueue } from "./workerGrid";

const wait = { since: 1, other: 1059, files: ["src/views/BoardNav.tsx", "src/ui/Bar.tsx"] };

function repo(issues: Partial<IssueModel>[]): RepoModel {
  return {
    account_id: "acc",
    full_name: "acme/atlas",
    issues: issues.map((i) => ({ number: 1, title: "", score: 0, labels: [], ...i })),
  } as unknown as RepoModel;
}

afterEach(() => {
  setLanguage("en");
});

describe("overlap wait on hover (#1576)", () => {
  it("names the other issue and the shared files", () => {
    setLanguage("en");
    expect(overlapWaitHint(wait)).toBe(
      "waits for #1059, same files: src/views/BoardNav.tsx, src/ui/Bar.tsx",
    );
    setLanguage("de");
    expect(overlapWaitHint(wait)).toBe(
      "wartet auf #1059, gleiche Dateien: src/views/BoardNav.tsx, src/ui/Bar.tsx",
    );
  });

  it("says it in every language, with the number and the files filled in", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      const text = overlapWaitHint(wait) ?? "";
      expect(text, lang).toContain("#1059");
      expect(text, lang).toContain("src/ui/Bar.tsx");
      expect(text, lang).not.toMatch(/[{}]/);
    }
  });

  it("gives a row without a wait no tooltip at all", () => {
    expect(overlapWaitHint(undefined)).toBeUndefined();
    expect(overlapWaitHint(null)).toBeUndefined();
  });

  it("carries the wait into the queue row, which shows it only as its hover text", () => {
    setLanguage("en");
    const queue = repoQueue(
      [
        repo([
          { number: 1062, readiness: "ready", score: 9, overlap_wait: wait },
          { number: 7, readiness: "ready", score: 1 },
        ]),
      ],
      { account: "acc", repo: "acme/atlas" },
    );
    expect(queue.map((e) => [e.number, e.overlapWait])).toEqual([
      [1062, wait],
      [7, null],
    ]);
    // The row's button carries the text as its title; the row itself shows nothing more.
    const html = renderToStaticMarkup(
      createElement("button", { title: overlapWaitHint(queue[0]?.overlapWait) }, "#1062"),
    );
    expect(html).toBe(
      '<button title="waits for #1059, same files: src/views/BoardNav.tsx, src/ui/Bar.tsx">#1062</button>',
    );
    expect(overlapWaitHint(queue[1]?.overlapWait)).toBeUndefined();
  });
});

describe("board row hover text (#1112)", () => {
  const title = "Add a keyboard shortcut for the next question";

  it("shows the full title, which the row cuts after two lines", () => {
    expect(boardItemHint(title, undefined)).toBe(title);
    expect(boardItemHint(title, null)).toBe(title);
  });

  it("adds the overlap wait on a line of its own", () => {
    setLanguage("en");
    expect(boardItemHint(title, wait)).toBe(
      `${title}\nwaits for #1059, same files: src/views/BoardNav.tsx, src/ui/Bar.tsx`,
    );
  });
});
