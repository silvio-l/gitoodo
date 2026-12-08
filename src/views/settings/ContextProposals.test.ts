import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { ContextProposal, ProposalDecided, RepoContext } from "../../core/api";
import { LANGS, setLanguage, t, tIn, type MessageKey } from "../../i18n";
import { handlers } from "../../platform/browser";
import { ContextProposals, ProposalChanges } from "./ContextProposals";
import { proposalNotice } from "./RepoContext";

afterEach(() => {
  setLanguage("en");
});

const PROPOSAL: ContextProposal = {
  id: "1700-CLAUDE.md",
  account: "acc",
  repo: "o/app",
  file: "CLAUDE.md",
  path: "/home/someone/o/app/CLAUDE.md",
  before: "- old line\n- twice\n- twice\n",
  after: "- old line\n- twice\n",
  at: "2026-11-30T08:00:00Z",
  tokens_before: 1200,
  tokens_after: 950,
  changes: [
    {
      index: 1,
      op: "merge",
      file: "CLAUDE.md",
      before: "- twice\n- twice",
      after: "- twice",
      reason: "Both items say the same.",
      tokens_before: 6,
      tokens_after: 3,
    },
    {
      index: 2,
      op: "remove",
      file: "CLAUDE.md",
      before: "- gone",
      after: null,
      reason: "Outdated.",
      tokens_before: 3,
      tokens_after: 0,
    },
  ],
};

function render(proposals: readonly ContextProposal[], busy: string | null = null): string {
  return renderToStaticMarkup(
    createElement(ContextProposals, {
      proposals,
      busy,
      testId: "ctx-proposals",
      onAccept: () => undefined,
      onDiscard: () => undefined,
    }),
  );
}

describe("proposals of local context files (#2546)", () => {
  it("shows each proposal with its file, tokens, before/after and both decisions", () => {
    const html = render([PROPOSAL]);
    expect(html).toContain(t("repoContext.proposalsTitle"));
    expect(html).toMatch(/CLAUDE\.md: 1.?200 → 950 tokens/);
    expect(html).toContain("Show before/after");
    expect(html).toContain('aria-expanded="false"');
    // The before/after view opens on request only.
    expect(html).not.toContain("Both items say the same.");
    const diff = renderToStaticMarkup(createElement(ProposalChanges, { proposal: PROPOSAL }));
    expect(diff).toContain("Both items say the same.");
    expect(diff).toContain("Before");
    expect(diff).toContain("After");
    // A removed item has no after side.
    expect(diff).toContain("(removed)");
    expect(html).toContain('data-testid="ctx-proposals-1700-CLAUDE.md-accept"');
    expect(html).toContain('data-testid="ctx-proposals-1700-CLAUDE.md-discard"');
    expect(html).toContain(">Accept<");
    expect(html).toContain(">Discard<");
    expect(html).not.toContain("aria-disabled");
  });

  it("shows the whole file before and after when the proposal has no single changes", () => {
    const html = renderToStaticMarkup(
      createElement(ProposalChanges, {
        proposal: { ...PROPOSAL, changes: [], before: "", after: "- new\n" },
      }),
    );
    expect(html).toContain("(new)");
    expect(html).toContain("- new");
  });

  it("shows nothing while no proposal waits", () => {
    expect(render([])).toBe("");
  });

  it("holds both buttons while one proposal is decided", () => {
    const html = render([PROPOSAL], PROPOSAL.id);
    expect(html.match(/aria-disabled="true"/g)?.length).toBe(2);
    expect(html).toContain('aria-busy="true"');
  });

  it("names the backup after accepting and why nothing was written when outdated", () => {
    const accepted = proposalNotice("CLAUDE.md", {
      outcome: "accepted",
      backup: "/state/context-backups/acc/o_app/20261130T081530.250Z-CLAUDE.md",
    });
    expect(accepted?.role).toBe("status");
    expect(accepted?.text).toContain(
      "/state/context-backups/acc/o_app/20261130T081530.250Z-CLAUDE.md",
    );
    expect(accepted?.text).toContain("CLAUDE.md accepted");
    const stale = proposalNotice("CLAUDE.md", { outcome: "stale" });
    expect(stale?.role).toBe("alert");
    expect(stale?.text).toContain("nothing was written");
    expect(proposalNotice("CLAUDE.md", { outcome: "discarded" })).toBeNull();
    expect(proposalNotice("CLAUDE.md", { outcome: "missing" })).toBeNull();
  });

  it("has every text in all six languages, the backup and file in the notice", () => {
    const keys: readonly MessageKey[] = [
      "repoContext.proposalsTitle",
      "repoContext.proposalTokens",
      "repoContext.proposalShow",
      "repoContext.proposalBefore",
      "repoContext.proposalAfter",
      "repoContext.proposalNew",
      "repoContext.proposalRemoved",
      "repoContext.proposalAccept",
      "repoContext.proposalDiscard",
      "repoContext.proposalAccepted",
      "repoContext.proposalStale",
      "repoContext.proposalFailed",
    ];
    expect(LANGS.length).toBe(6);
    for (const language of LANGS) {
      for (const key of keys) {
        const text = tIn(language, key);
        expect(text, `${language} ${key}`).not.toBe(key);
        expect(text.trim(), `${language} ${key}`).not.toBe("");
      }
      expect(tIn(language, "repoContext.proposalAccepted")).toContain("{backup}");
      expect(tIn(language, "repoContext.proposalAccepted")).toContain("{file}");
      expect(tIn(language, "repoContext.proposalStale")).toContain("{file}");
      expect(tIn(language, "repoContext.proposalTokens")).toContain("{file}");
      expect(tIn(language, "repoContext.proposalAccept")).not.toBe(
        tIn(language, "repoContext.proposalDiscard"),
      );
    }
    setLanguage("de");
    expect(render([PROPOSAL])).toContain("Übernehmen");
  });
});

describe("the demo's local context proposal (#2546)", () => {
  const view = (repo: string) =>
    handlers["repo_context"]?.({ account: "acc", repo, refresh: false }) as RepoContext;
  const decide = (command: string, repo: string, id: string) =>
    handlers[command]?.({ account: "acc", repo, id }) as ProposalDecided;
  /** A demo repository without an open pull request (the demo opens one where the sum is 0 mod 3). */
  const quiet = (name: string) => {
    for (let n = 0; ; n += 1) {
      const repo = `o/${name}-${String(n)}`;
      if (view(repo).last_run?.state !== "open") return repo;
    }
  };

  it("waits in a repository without an open pull request; accepting names a backup", () => {
    const repo = quiet("accept");
    const [proposal] = view(repo).proposals;
    expect(proposal?.file).toBe("GEMINI.md");
    expect(proposal?.changes.length).toBe(2);
    const accepted = decide("accept_context_proposal", repo, proposal?.id ?? "");
    expect(accepted.outcome).toBe("accepted");
    expect(accepted.outcome === "accepted" && accepted.backup).toContain("context-backups");
    expect(view(repo).proposals).toEqual([]);
    expect(decide("accept_context_proposal", repo, proposal?.id ?? "").outcome).toBe("missing");
  });

  it("is gone after discarding", () => {
    const repo = quiet("discard");
    const [proposal] = view(repo).proposals;
    expect(decide("discard_context_proposal", repo, proposal?.id ?? "").outcome).toBe("discarded");
    expect(view(repo).proposals).toEqual([]);
  });
});
