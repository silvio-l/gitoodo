import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { IssueModel } from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { RouterProvider } from "../../state/router";
import { ApprovalFact, BoardSheet } from "./BoardSheet";
import { workerNote } from "./workerPlace";

function issue(extra: Partial<IssueModel>): IssueModel {
  return {
    number: 1512,
    title: "Modelle",
    html_url: "https://forge.example/o/r/issues/1512",
    labels: [],
    readiness: "needs-approval",
    dependencies: [],
    cycle: false,
    score: 516,
    ...extra,
  };
}

function render(model: IssueModel, onApprovals?: () => void): string {
  return renderToStaticMarkup(
    createElement(ApprovalFact, { issue: model, account: "a", repo: "o/r", onApprovals }),
  );
}

afterEach(() => {
  setLanguage("system");
});

describe("the sheet's approval row (#1677)", () => {
  it("shows nothing where the issue waits for no approval", () => {
    // A held issue of a deleted account: the core sends no approval reason for it any more.
    expect(render(issue({ readiness: "held" }))).toBe("");
    expect(render(issue({ reason: "approved", readiness: "ready" }))).toBe("");
  });

  it("names the author and approves with one click where nobody asked yet", () => {
    setLanguage("de");
    const html = render(issue({ reason: "untrusted_author", author: "mallory" }), () => undefined);
    expect(html).toContain(t("control.reasonUntrusted"));
    expect(html).toContain("mallory");
    expect(html).toContain('data-testid="dashboard-orchestrator-sheet-approve"');
    expect(html).toContain(t("control.reasonApproveNow"));
    // No link to an approval that is not listed anywhere.
    expect(html).not.toContain('data-testid="dashboard-orchestrator-sheet-approvals"');
  });

  it("leads to the approvals where the classifier asked on the issue", () => {
    setLanguage("de");
    const html = render(
      issue({ reason: "untrusted_author", author: "Ghost", readiness: "needs-human" }),
      () => undefined,
    );
    expect(html).toContain('data-testid="dashboard-orchestrator-sheet-approvals"');
    expect(html).toContain(t("control.reasonUntrustedOpen"));
    expect(html).not.toContain('data-testid="dashboard-orchestrator-sheet-approve"');
    // A deleted account reads as such, not as "Ghost".
    expect(html).toContain(t("control.reasonUntrustedHintDeleted"));
    expect(html).not.toContain("Ghost");
  });

  it("reads a worker's proposal as one, never as an untrusted author", () => {
    setLanguage("en");
    const html = render(issue({ reason: "follow_up" }));
    expect(html).toContain(t("control.reasonFollowUp"));
    expect(html).toContain(t("control.reasonFollowUpHint"));
    expect(html).not.toContain(t("control.reasonUntrusted"));
  });
});

function renderSheet(model: IssueModel): string {
  return renderToStaticMarkup(
    createElement(
      RouterProvider,
      null,
      createElement(BoardSheet, {
        target: {
          account: "a",
          repo: "o/r",
          number: model.number,
          title: model.title,
          url: model.html_url,
          issue: model,
          release: null,
        },
        agent: { availability: { ok: true }, name: "Claude" },
        running: false,
        worker: workerNote(model, undefined, 1_000),
        onTerminal: () => undefined,
        onClose: () => undefined,
      }),
    ),
  );
}

describe("the sheet's pull request and worker facts (#2415)", () => {
  it("shows the pull request link and no orphan worker row for an in-review issue", () => {
    setLanguage("de");
    const html = renderSheet(
      issue({
        readiness: "in-review",
        labels: ["gitoodo", "in-review"],
        pull: {
          number: 42,
          html_url: "https://forge.example/o/r/pulls/42",
          auto_merge: false,
        },
      }),
    );
    expect(html).toContain('data-testid="dashboard-orchestrator-sheet-pull"');
    expect(html).toContain('data-testid="dashboard-orchestrator-sheet-pull-open"');
    expect(html).toContain("#42");
    expect(html).toContain(t("dashboard.orchInReview"));
    expect(html).not.toContain('data-testid="dashboard-orchestrator-sheet-worker"');
  });

  it("explains why an orphaned in-progress issue has no worker and omits the pull row", () => {
    setLanguage("de");
    const html = renderSheet(
      issue({
        readiness: "in-progress",
        labels: ["gitoodo", "in-progress"],
      }),
    );
    expect(html).toContain('data-testid="dashboard-orchestrator-sheet-worker"');
    expect(html).toContain("„in Arbeit“, aber kein Worker (ohne Reservierung)");
    expect(html).not.toContain('data-testid="dashboard-orchestrator-sheet-pull"');
  });
});
