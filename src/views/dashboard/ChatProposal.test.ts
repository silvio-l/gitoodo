import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ProjectPreview, Proposal, ProposalState, ProposalView } from "../../core/types";
import { t } from "../../i18n";
import { ChatProposal, createBlocked } from "./ChatProposal";

function view(
  change: Proposal["change"],
  number: number | null,
  state: ProposalState = { phase: "pending" },
  body: string | null = null,
): ProposalView {
  return {
    id: "p1",
    proposal: { account: "a", repo: "o/r", number, item_kind: "issue", change },
    state,
    preview: { title: number === null ? null : "Crash", body, before: null, after: null },
    preview_error: null,
  };
}

function render(card: ProposalView): string {
  return renderToStaticMarkup(
    createElement(ChatProposal, {
      entryKey: 3,
      toolId: "p1",
      card: { view: card, busy: false, failure: null },
    }),
  );
}

describe("chat proposal card: changes beyond the forge (M2)", () => {
  it("shows an answer with the exact comment and waits for the OK", () => {
    const html = render(
      view(
        { kind: "answer", block_id: "q1", answers: [], free_text: "ok" },
        7,
        { phase: "pending" },
        "1. yes",
      ),
    );
    expect(html).toContain(t("dashboard.chatProposalAnswer"));
    expect(html).toContain("o/r #7");
    expect(html).toContain("1. yes");
    expect(html).toContain('data-testid="chat-proposal-3-apply"');
    expect(html).toContain('data-testid="chat-proposal-3-discard"');
  });

  it("names pausing, resuming and stopping a worker, each behind the OK", () => {
    const cases = [
      [{ kind: "pause_repo" }, null, "dashboard.chatProposalPauseRepo", "o/r"],
      [{ kind: "resume_repo" }, null, "dashboard.chatProposalResumeRepo", "o/r"],
      [{ kind: "stop_worker" }, 7, "dashboard.chatProposalStopWorker", "o/r #7"],
    ] as const;
    for (const [change, number, key, target] of cases) {
      const html = render(view(change, number));
      expect(html).toContain(t(key));
      expect(html).toContain(`>${target}<`);
      expect(html).toContain('data-testid="chat-proposal-3-apply"');
    }
  });

  it("offers no link for an applied local change, but does for a forge write", () => {
    const local = render(view({ kind: "pause_repo" }, null, { phase: "applied", link: "" }));
    expect(local).not.toContain('data-testid="chat-proposal-3-link"');
    expect(local).toContain(t("dashboard.chatProposalApplied"));
    const forge = render(
      view({ kind: "reopen" }, 7, { phase: "applied", link: "https://forge.example/o/r/issues/7" }),
    );
    expect(forge).toContain('data-testid="chat-proposal-3-link"');
  });
});

describe("chat proposal card: a new repository (#1654)", () => {
  const change = {
    kind: "create_repo",
    private: true,
    folder: "~/p/app",
    autopilot: false,
  } as const;
  const repoView = (folder: ProjectPreview | null): ProposalView => ({
    id: "p1",
    proposal: { account: "a", repo: "me/app", number: null, item_kind: "issue", change },
    state: { phase: "pending" },
    preview: null,
    preview_error: null,
    setup: folder,
  });
  const plan = {
    repo_exists: false,
    steps: [
      { kind: "create-repo", detail: "me/app" },
      { kind: "local-copy", detail: "/p/app" },
      { kind: "activate", detail: "paused" },
    ],
    skipped: [],
  } as const;

  it("shows the repo, its folder, the activation and the steps behind the OK", () => {
    const html = render(repoView({ plan, folder: { kind: "clone" } }));
    expect(html).toContain(t("dashboard.chatProposalCreateRepo"));
    expect(html).toContain(">me/app<");
    expect(html).toContain("~/p/app");
    expect(html).toContain(t("dashboard.chatProposalActivatePaused"));
    expect(html).toContain(t("projectSetup.folderClone"));
    expect(html).toContain(t("projectSetup.stepLocalCopy"));
    expect(html).toContain(t("projectSetup.stepActivate"));
    expect(html).not.toMatch(/data-testid="chat-proposal-3-apply"[^>]*disabled/);
    expect(html).not.toContain('data-testid="chat-proposal-3-blocked"');
  });

  it("shows the suggested file and its contents for an existing repository", () => {
    const suggested = {
      ...plan,
      repo_exists: true,
      suggestions: [{ path: "CLAUDE.md", content: "## Test strategy" }],
    };
    const html = render(repoView({ plan: suggested, folder: null }));
    expect(html).toContain("CLAUDE.md");
    expect(html).toContain("## Test strategy");
  });

  it("holds the OK for secret-looking files and refused folders", () => {
    const secrets = repoView({
      plan,
      folder: {
        kind: "publish",
        init: true,
        commit: true,
        files: 2,
        gitignore: false,
        secrets: [".env"],
        large: [],
        uncommitted: false,
        branch: null,
      },
    });
    expect(createBlocked(secrets)).toBe(true);
    const html = render(secrets);
    expect(html).toContain(".env");
    expect(html).toContain('data-testid="chat-proposal-3-blocked"');
    expect(html).toMatch(/disabled=""[^>]*data-testid="chat-proposal-3-apply"/);
    const refused = repoView({
      plan,
      folder: { kind: "refused", reason: "inside_repo", detail: null },
    });
    expect(createBlocked(refused)).toBe(true);
    expect(render(refused)).toContain(t("projectSetup.folderInsideRepo"));
    expect(createBlocked(repoView(null))).toBe(false);
  });
});
