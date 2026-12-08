import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { demoParseApprovalPolicy } from "../../platform/demo/approvalPolicy";
import type { ApprovalGap, ApprovalPolicyView, ApprovalPreview } from "../../core/api";
import {
  canProposePolicy,
  CodeOwnersNote,
  gapsNeedConfirmation,
  gapText,
  startPolicyText,
} from "./ApprovalPolicy";

const VALID_YAML = `mode: observe
rules:
  - purpose: Docs
    paths: ["docs/**"]
    seats: 0
    gitoodo: merges
`;

function makeView(foundText: string | null): ApprovalPolicyView {
  return {
    branch: "dev",
    found:
      foundText === null
        ? null
        : { branch: "dev", path: ".gitoodo/approvals.yml", text: foundText, sha: "abc" },
    preview: demoParseApprovalPolicy(foundText ?? VALID_YAML),
    suggestion: VALID_YAML,
    codeowners: null,
  };
}

describe("ApprovalPolicy helpers", () => {
  it("starts with the default-branch file or falls back to the starter example", () => {
    expect(startPolicyText(makeView(null))).toBe(VALID_YAML);
    expect(startPolicyText(makeView("mode: enforce\n"))).toBe("mode: enforce\n");
  });

  it("refuses to propose empty, unchanged, or invalid policies", () => {
    const view = makeView(VALID_YAML);
    const validPreview = demoParseApprovalPolicy(VALID_YAML);
    const brokenPreview = demoParseApprovalPolicy("mode: strict\n");

    expect(canProposePolicy(view, "", validPreview)).toBe(false);
    expect(canProposePolicy(view, VALID_YAML, validPreview)).toBe(false);
    expect(canProposePolicy(view, "mode: strict\n", brokenPreview)).toBe(false);
    expect(canProposePolicy(view, VALID_YAML.replace("observe", "enforce"), validPreview)).toBe(
      true,
    );
  });

  it("reports line numbers in the demo preview for invalid policies", () => {
    const res = demoParseApprovalPolicy("mode: strict\n\tbad: 1\n");
    expect(res.status).toBe("broken");
    if (res.status === "broken") {
      expect(res.broken.problems.map((p) => p.line)).toEqual([1, 2]);
    }
  });

  it("asks to confirm gaps only for an enforcing policy that has any (#2372)", () => {
    const open = `mode: enforce
rules:
  - purpose: Docs
    paths: ["docs/**"]
    seats: 0
`;
    const closed = `mode: enforce
default:
  seats: 1
rules:
  - purpose: Docs
    paths: ["docs/**"]
    seats: 1
`;
    const view = makeView(VALID_YAML);
    const openPreview = demoParseApprovalPolicy(open);
    expect(gapsNeedConfirmation(openPreview)).toBe(true);
    expect(canProposePolicy(view, open, openPreview)).toBe(false);
    expect(canProposePolicy(view, open, openPreview, true)).toBe(true);
    const closedPreview = demoParseApprovalPolicy(closed);
    expect(gapsNeedConfirmation(closedPreview)).toBe(false);
    expect(canProposePolicy(view, closed, closedPreview)).toBe(true);
    const observing = demoParseApprovalPolicy(open.replace("enforce", "observe"));
    expect(gapsNeedConfirmation(observing)).toBe(false);
  });

  it("names the block every gap comes from", () => {
    const preview: ApprovalPreview = demoParseApprovalPolicy(`mode: enforce
rules:
  - purpose: Docs
    paths: ["docs/**"]
    seats: 0
`);
    expect(preview.status).toBe("valid");
    if (preview.status !== "valid") return;
    const texts = preview.gaps.map(gapText);
    expect(texts).toHaveLength(2);
    expect(texts[1]).toContain("Docs");
    const worker: ApprovalGap = {
      kind: "unsatisfiable",
      block: { kind: "rule", purpose: "Billing", line: 4, override_line: 9, when: "lines > 3" },
      reason: { kind: "only_worker", worker: "bot" },
    };
    const sentence = gapText(worker);
    expect(sentence).toContain("Billing");
    expect(sentence).toContain("@bot");
    expect(sentence).toContain("lines > 3");
  });
});

describe("CodeOwnersNote (#2384)", () => {
  it("names the source file and every line it could not carry over", () => {
    const html = renderToStaticMarkup(
      createElement(CodeOwnersNote, {
        codeowners: {
          path: ".github/CODEOWNERS",
          rules: 3,
          skipped: [
            { line: 8, text: "!/gen/ @bob", reason: "pattern" },
            { line: 10, text: "/mail/ mail@example.com", reason: "owner" },
          ],
        },
        testId: "note",
      }),
    );
    expect(html).toContain(".github/CODEOWNERS");
    expect(html).toContain("!/gen/ @bob");
    expect(html).toContain("/mail/ mail@example.com");
    expect(html.match(/<li/g)).toHaveLength(2);
  });

  it("lists nothing when every line was carried over", () => {
    const html = renderToStaticMarkup(
      createElement(CodeOwnersNote, {
        codeowners: { path: "CODEOWNERS", rules: 2, skipped: [] },
        testId: "note",
      }),
    );
    expect(html).toContain("CODEOWNERS");
    expect(html).not.toContain("<li");
  });
});
