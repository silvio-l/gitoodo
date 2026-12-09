import { beforeEach, describe, expect, it } from "vitest";
import type { RepoModel } from "../../core/types";
import {
  DEMO_PUBLISHED_FINDING,
  applyDemoFinding,
  resetDemoFindings,
  withDemoFinding,
} from "./findings";

const repo = { account_id: "a", full_name: "alex/x" } as unknown as RepoModel;

describe("demo card for a published release", () => {
  beforeEach(resetDemoFindings);

  it("shows only at the first repository", () => {
    expect(withDemoFinding(repo, false).findings).toBeUndefined();
    expect(withDemoFinding(repo, true).findings).toEqual([DEMO_PUBLISHED_FINDING]);
  });

  it("moving the issues settles the card, once", () => {
    const args = {
      account: "a",
      repo: "alex/x",
      kind: DEMO_PUBLISHED_FINDING.kind,
      fingerprint: DEMO_PUBLISHED_FINDING.fingerprint,
      option: "move:902",
    };
    expect(applyDemoFinding(args)).toBe(2);
    expect(withDemoFinding(repo, true).findings).toBeUndefined();
    expect(() => applyDemoFinding(args)).toThrow();
  });
});
