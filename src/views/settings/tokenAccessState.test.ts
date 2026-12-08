import { describe, expect, it } from "vitest";
import type { ServiceTokenAccess } from "../../core/api";
import { allReadable, grantOutcome, tokenAccessRows, tokenAccessView } from "./tokenAccessState";

describe("service token access (#369)", () => {
  it("maps every state to its tone and the one fix", () => {
    const cases: [ServiceTokenAccess, string | null, string | null][] = [
      ["readable", "ok", null],
      ["needsPrompt", "attention", "grant"],
      ["missing", "attention", null],
      ["failed", "muted", "recheck"],
      ["unsupported", null, null],
    ];
    for (const [access, tone, action] of cases) {
      const view = tokenAccessView(access);
      expect([access, view?.tone ?? null, view?.action ?? null]).toEqual([access, tone, action]);
    }
  });

  it("keeps the backend order, names rows by label and skips unsupported accounts", () => {
    const rows = tokenAccessRows(
      [
        { account: "b", access: "needsPrompt" },
        { account: "s", access: "unsupported" },
        { account: "a", access: "readable" },
        { account: "gone", access: "failed" },
      ],
      [
        { id: "a", label: "Work" },
        { id: "b", label: "  " },
      ],
    );
    expect(rows.map((r) => [r.account, r.name, r.action])).toEqual([
      ["b", "b", "grant"],
      ["a", "Work", null],
      ["gone", "gone", "recheck"],
    ]);
    expect(allReadable(rows)).toBe(false);
    expect(allReadable(rows.filter((r) => r.tone === "ok"))).toBe(true);
    expect(allReadable([])).toBe(false);
  });

  it("tells a declined prompt from a failed grant", () => {
    expect(grantOutcome("readable")).toBeNull();
    expect(grantOutcome("needsPrompt")).toBe("setup.tokenDeclined");
    expect(grantOutcome("failed")).toBe("setup.tokenGrantFailed");
    expect(grantOutcome("missing")).toBe("setup.tokenGrantFailed");
  });
});
