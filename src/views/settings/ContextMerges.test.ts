import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { ContextMerge, ProposalDecided, RepoContext } from "../../core/api";
import { LANGS, setLanguage, t, tIn, type MessageKey } from "../../i18n";
import { handlers } from "../../platform/browser";
import { ContextMerges, mergeReferences } from "./ContextMerges";
import { mergeNotice } from "./RepoContext";

afterEach(() => {
  setLanguage("en");
});

const MERGE: ContextMerge = {
  id: "1700-o_app",
  account: "acc",
  repo: "o/app",
  folder: "/home/someone/o/app",
  files: [
    {
      name: "CLAUDE.md",
      content: "- one rule\n- two rules\n- three rules\n",
      modified: "2026-11-30T08:00:00Z",
      tokens: 12,
    },
    {
      name: "AGENTS.md",
      content: "- one rule\n- two rules\n- three rules\n- a stale rule\n",
      modified: null,
      tokens: 16,
    },
  ],
  source: "CLAUDE.md",
  similarity: 100,
  at: "2026-11-30T09:00:00Z",
};

function render(merges: readonly ContextMerge[], busy: string | null = null): string {
  return renderToStaticMarkup(
    createElement(ContextMerges, {
      merges,
      busy,
      testId: "ctx-merges",
      onAccept: () => undefined,
      onDiscard: () => undefined,
    }),
  );
}

describe("merging duplicate local context files (#2547)", () => {
  it("shows the files, the proposed source as a choice, the plan and both decisions", () => {
    const html = render([MERGE]);
    expect(html).toContain(t("repoContext.mergeTitle"));
    // The share of the smaller file the other has too: AGENTS.md has a line more, so not "the same".
    expect(html).toContain("CLAUDE.md and AGENTS.md overlap by 100%.");
    expect(html).toContain(">Source<");
    // The file changed last is the source; the other may be picked instead.
    expect(html).toMatch(/checked="" value="CLAUDE.md"/);
    expect(html).not.toMatch(/checked="" value="AGENTS.md"/);
    expect(html).toContain('data-testid="ctx-merges-1700-o_app-source-AGENTS.md"');
    expect(html).toContain("12 tokens, changed");
    // The day and minute are enough; the exact time is in the title.
    expect(html).not.toMatch(/changed [^<]*\d:\d\d:\d\d/);
    expect(html).toMatch(/title="[^"]*\d:\d\d:\d\d[^"]*">12 tokens, changed/);
    // Without a time only the tokens.
    expect(html).toContain(">16 tokens<");
    expect(html).toContain(
      "CLAUDE.md stays the source; AGENTS.md will point to it. Every file is backed up first.",
    );
    // The contents open on request only.
    expect(html).toContain('aria-expanded="false"');
    expect(html).not.toContain("a stale rule");
    expect(html).toContain(">Merge<");
    expect(html).toContain(">Keep apart<");
    expect(html).not.toContain("aria-disabled");
  });

  it("names every other file as a reference of the chosen source", () => {
    expect(mergeReferences(MERGE, "CLAUDE.md")).toEqual(["AGENTS.md"]);
    expect(mergeReferences(MERGE, "AGENTS.md")).toEqual(["CLAUDE.md"]);
  });

  it("shows nothing while no merge waits and holds the buttons while one is decided", () => {
    expect(render([])).toBe("");
    const html = render([MERGE], MERGE.id);
    expect(html.match(/aria-disabled="true"/g)?.length).toBe(2);
    expect(html.match(/disabled=""/g)?.length).toBe(2);
  });

  it("names the source and the backups after merging and why nothing was written when outdated", () => {
    const merged = mergeNotice(MERGE, "AGENTS.md", {
      outcome: "accepted",
      backup: "/state/context-backups/acc/o_app",
    });
    expect(merged?.role).toBe("status");
    expect(merged?.text).toBe(
      "Merged: AGENTS.md is the source. The old versions are backed up in /state/context-backups/acc/o_app",
    );
    const stale = mergeNotice(MERGE, "CLAUDE.md", { outcome: "stale" });
    expect(stale?.role).toBe("alert");
    expect(stale?.text).toContain("CLAUDE.md and AGENTS.md changed");
    expect(mergeNotice(MERGE, "CLAUDE.md", { outcome: "discarded" })).toBeNull();
    expect(mergeNotice(MERGE, "CLAUDE.md", { outcome: "missing" })).toBeNull();
  });

  it("has every text in all six languages with its placeholders", () => {
    const keys: Record<string, readonly string[]> = {
      "repoContext.mergeTitle": [],
      "repoContext.mergeLead": ["{files}", "{similarity}"],
      "repoContext.mergeSource": [],
      "repoContext.mergeFacts": ["{tokens}", "{changed}"],
      "repoContext.mergeTokens": ["{tokens}"],
      "repoContext.mergePlan": ["{source}", "{references}"],
      "repoContext.mergeShow": [],
      "repoContext.mergeAccept": [],
      "repoContext.mergeDiscard": [],
      "repoContext.mergeAccepted": ["{source}", "{backup}"],
      "repoContext.mergeStale": ["{files}"],
    };
    expect(LANGS.length).toBe(6);
    for (const language of LANGS) {
      for (const [key, vars] of Object.entries(keys)) {
        const text = tIn(language, key as MessageKey);
        expect(text, `${language} ${key}`).not.toBe(key);
        expect(text.trim(), `${language} ${key}`).not.toBe("");
        for (const v of vars) expect(text, `${language} ${key}`).toContain(v);
      }
      expect(tIn(language, "repoContext.mergeAccept")).not.toBe(
        tIn(language, "repoContext.mergeDiscard"),
      );
    }
    setLanguage("de");
    expect(render([MERGE])).toContain("Zusammenführen");
  });
});

describe("the demo's merge proposal (#2547)", () => {
  const view = (repo: string) =>
    handlers["repo_context"]?.({ account: "acc", repo, refresh: false }) as RepoContext;
  const decide = (command: string, repo: string, id: string, source = "") =>
    handlers[command]?.({ account: "acc", repo, id, source }) as ProposalDecided;
  const quiet = (name: string) => {
    for (let n = 0; ; n += 1) {
      const repo = `o/${name}-${String(n)}`;
      if (view(repo).last_run?.state !== "open") return repo;
    }
  };

  it("waits with CLAUDE.md as the source; merging with another source names the backups", () => {
    const repo = quiet("merge");
    const [merge] = view(repo).merges;
    expect(merge?.source).toBe("CLAUDE.md");
    expect(merge?.files.map((file) => file.name)).toEqual(["CLAUDE.md", "AGENTS.md"]);
    const merged = decide("accept_context_merge", repo, merge?.id ?? "", "AGENTS.md");
    expect(merged.outcome === "accepted" && merged.backup).toContain("context-backups");
    expect(view(repo).merges).toEqual([]);
  });

  it("is gone after keeping the files apart", () => {
    const repo = quiet("apart");
    const [merge] = view(repo).merges;
    expect(decide("discard_context_merge", repo, merge?.id ?? "").outcome).toBe("discarded");
    expect(view(repo).merges).toEqual([]);
  });
});
