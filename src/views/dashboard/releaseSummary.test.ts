import { describe, expect, it } from "vitest";

import type { ReleaseItem, ReleaseReport } from "../../core/types";
import { releaseViewState, type ReleaseRepoView } from "./release";
import {
  formatReleaseSummary,
  hasReleaseSummary,
  type ReleaseSummaryTexts,
} from "./releaseSummary";

const TEXTS: ReleaseSummaryTexts = {
  title: "Release plan",
  state: { open: "Open", "in-progress": "In progress", merged: "Merged", closed: "Closed" },
  progress: (done, total) => `${String(done)} of ${String(total)} done`,
  via: "Planned with Gitoodo",
};

function item(
  number: number,
  state: ReleaseItem["state"],
  title: string,
  url: string,
): ReleaseItem {
  return { number, title, html_url: url, state, reason: "label" };
}

function repos(report: ReleaseReport): readonly ReleaseRepoView[] {
  const view = releaseViewState(report);
  return view.kind === "ready" ? view.repos : [];
}

const PLAN = repos({
  polled_at: "2026-11-16T10:00:00Z",
  repos: [
    {
      account_id: "work-account-7",
      full_name: "acme/app",
      release: {
        enabled: true,
        items: [
          item(12, "merged", "Login\nflow", "https://forge.example/acme/app/issues/12"),
          item(
            14,
            "in-progress",
            "Fix [link](x) *bold*",
            "https://user:secret@forge.example/acme/app/issues/14?token=abc#c1",
          ),
          item(15, "open", "Docs", "not a url"),
        ],
      },
    },
    { account_id: "work-account-7", full_name: "acme/idle", release: { enabled: true, items: [] } },
    {
      account_id: "private-9",
      full_name: "acme/lib",
      release: {
        enabled: true,
        items: [item(3, "closed", "Old", "https://github.com/acme/lib/issues/3")],
      },
    },
  ],
});

describe("release summary (#712)", () => {
  it("formats repo, progress and items with cleaned links", () => {
    expect(formatReleaseSummary(PLAN, TEXTS, null)).toMatchInlineSnapshot(`
      "## Release plan

      ### acme/app

      1 of 3 done (33 %)

      - [ ] #15 Docs · Open
      - [ ] #14 Fix \\[link\\](x) \\*bold\\* · In progress · https://forge.example/acme/app/issues/14
      - [x] #12 Login flow · Merged · https://forge.example/acme/app/issues/12

      ### acme/lib

      1 of 1 done (100 %)

      - [x] #3 Old · Closed · https://github.com/acme/lib/issues/3
      "
    `);
  });

  it("never contains accounts, credentials, queries or worker names", () => {
    const text = formatReleaseSummary(PLAN, TEXTS, null);
    for (const secret of ["work-account-7", "private-9", "user", "secret", "token", "#c1"]) {
      expect(text).not.toContain(secret);
    }
  });

  it("appends the Gitoodo link only when asked", () => {
    expect(formatReleaseSummary(PLAN, TEXTS, null)).not.toContain("Gitoodo");
    const linked = formatReleaseSummary(PLAN, TEXTS, "https://github.com/silvio-l/gitoodo");
    expect(
      linked.trimEnd().endsWith("Planned with Gitoodo: https://github.com/silvio-l/gitoodo"),
    ).toBe(true);
  });

  it("has nothing to copy for an empty plan", () => {
    expect(hasReleaseSummary([])).toBe(false);
    expect(hasReleaseSummary(PLAN.filter((r) => r.items.length === 0))).toBe(false);
    expect(hasReleaseSummary(PLAN)).toBe(true);
  });
});
