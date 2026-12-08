import { describe, expect, it } from "vitest";
import type { ReadinessItem } from "../../core/api";
import { setupProblems } from "./setupCheckModel";

const item = (over: Partial<ReadinessItem> & Pick<ReadinessItem, "id">): ReadinessItem => ({
  state: "fits",
  reason: null,
  detail: null,
  fixable: false,
  ...over,
});

describe("setup check", () => {
  it("shows only the rule items that need a change, with the card's action", () => {
    const rows = setupProblems(
      [
        item({ id: "labels", state: "needs-change", reason: "labels-missing", fixable: true }),
        item({ id: "approvals", state: "needs-change", reason: "approvals-required", detail: "2" }),
        item({ id: "worker-push" }),
        item({
          id: "merge-account",
          state: "needs-change",
          reason: "merge-account-not-allowed",
          detail: "bot",
          fixable: true,
        }),
        item({ id: "reporting-checks", state: "unreadable", reason: "denied" }),
      ],
      "gitea",
      "https://forge.example",
      "acme/app",
    );
    expect(rows.map((r) => r.id)).toEqual(["merge-account", "approvals"]);
    expect(rows[0]?.action).toEqual({ kind: "fix" });
    expect(rows[1]?.action).toEqual({
      kind: "manual",
      url: "https://forge.example/acme/app/settings/branches",
    });
  });

  it("is empty when the rule fits or could not be read", () => {
    expect(
      setupProblems(
        [item({ id: "merge-account" }), item({ id: "target-branch", state: "needs-change" })],
        "github",
        "",
        "acme/app",
      ),
    ).toEqual([]);
  });
});
