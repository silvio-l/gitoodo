// "Vorschlag" in "Ins nächste Release": the button is there whenever the suggestion would add
// something, also when only what the release's own issues need is missing.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { IssueModel, PlannedRelease, ReleaseItem } from "../../core/types";
import { ReleaseAddDialog } from "./ReleaseAddDialog";

// The app's stores have no server snapshot: read them as they are, like on the client.
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useSyncExternalStore: (_: unknown, get: () => unknown) => get(),
}));

const REPO = "o/app";

function issue(number: number, extra: Partial<IssueModel> = {}): IssueModel {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: "",
    labels: [],
    readiness: "blocked",
    dependencies: [],
    cycle: false,
    score: 0,
    ...extra,
  };
}

const item = (number: number): ReleaseItem => ({
  number,
  title: `Issue ${String(number)}`,
  html_url: "",
  state: "open",
  reason: "milestone",
});

function render(issues: readonly IssueModel[], members: readonly number[]): string {
  const release: PlannedRelease = {
    id: 7,
    title: "v1.0.0",
    next: true,
    items: members.map(item),
  };
  return renderToStaticMarkup(
    createElement(ReleaseAddDialog, {
      targets: [{ key: "a/o/app", accountId: "a", fullName: REPO }],
      initial: "a/o/app",
      issuesOf: () => issues,
      membersOf: () => new Set(members),
      releasesOf: () => [release],
      onCreate: () => undefined,
      onDone: () => undefined,
      onClose: () => undefined,
    }),
  );
}

/** The opening tag of the element with `data-testid="<testId>"`. */
function tagOf(html: string, testId: string): string {
  const tag = new RegExp(`<[a-z]+\\s[^>]*data-testid="${testId}"[^>]*>`).exec(html)?.[0];
  if (tag === undefined) throw new Error(`no element with data-testid="${testId}"`);
  return tag;
}

describe("ReleaseAddDialog suggestion", () => {
  const member = issue(10, {
    dependencies: [`${REPO}#20`],
    release: "milestone",
    milestone: "v1.0.0",
  });

  it("is enabled when only a dependency of the release's issues is missing", () => {
    // Nothing urgent and nothing ready: only #20, which member #10 needs, is to suggest.
    const html = render([member, issue(20), issue(30)], [10]);
    expect(tagOf(html, "release-add-suggest")).not.toContain("disabled");
  });

  it("is disabled when there is nothing to suggest", () => {
    const html = render([{ ...member, dependencies: [] }, issue(20), issue(30)], [10]);
    expect(tagOf(html, "release-add-suggest")).toContain("disabled");
  });
});
