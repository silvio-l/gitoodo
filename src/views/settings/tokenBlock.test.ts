import { describe, expect, it } from "vitest";

import type { ForgeKind, RightName, RightNeed, RightsMode } from "../../core/types";
import { confirmCovers } from "./rights";
import { blockGaps, onlyGaps, ROLE_TERM, rowKey, tokenBlock, type TokenBlock } from "./tokenBlock";

// The core's table (`crates/core/src/forge/rights.rs`), as `token_rights_required` sends it.
const RIGHTS: Record<RightsMode, RightName[]> = {
  direct: ["push", "issues"],
  orchestrator: ["push", "merge", "repo_settings", "labels", "issues", "statuses"],
};
// Optional rights the core lists last (#978); GitLab's `api` covers them.
const OPTIONAL: Record<RightsMode, RightName[]> = { direct: [], orchestrator: ["manage_repos"] };
const FINE: Record<RightName, string[]> = {
  push: ["Contents: Read and write"],
  merge: ["Contents: Read and write", "Pull requests: Read and write"],
  repo_settings: ["Administration: Read and write"],
  labels: ["Issues: Read and write", "Pull requests: Read and write"],
  issues: ["Issues: Read and write"],
  statuses: ["Commit statuses: Read and write"],
  manage_repos: ["Administration: Read and write"],
};

function needs(kind: ForgeKind, mode: RightsMode | null): RightNeed[] {
  if (mode === null) return [];
  const optional = kind === "gitlab" ? [] : OPTIONAL[mode];
  return [...RIGHTS[mode], ...optional].map((right) => ({
    right,
    key: `rights.${right}`,
    scopes:
      right === "manage_repos"
        ? kind === "github"
          ? ["delete_repo"]
          : ["write:organization"]
        : kind === "github"
          ? right === "statuses"
            ? ["repo", "repo:status"]
            : ["repo"]
          : kind === "gitlab"
            ? ["api"]
            : right === "labels" || right === "issues"
              ? ["write:issue"]
              : ["write:repository"],
    permissions: kind === "github" ? FINE[right] : [],
    role: right === "repo_settings" || right === "manage_repos" ? "admin" : "write",
    optional: optional.includes(right),
  }));
}

const terms = (block: TokenBlock, set: string): string[] =>
  block.sets.find((s) => s.id === set)?.rows.map((r) => r.term) ?? [];

const reasons = (block: TokenBlock, set: string, id: string): readonly string[] =>
  block.sets.find((s) => s.id === set)?.rows.find((r) => r.id === id)?.reasons ?? [];

describe("one permissions block per forge and mode (#732)", () => {
  it("Forgejo/Gitea: one level per category, the highest wins, the rest on No access", () => {
    const questions = tokenBlock("gitea", needs("gitea", null));
    expect(terms(questions, "gitea")).toEqual([
      "user: Read",
      "repository: Read",
      "issue: Read and write",
    ]);
    expect(questions.role).toBe("read");
    expect(questions.sets[0]?.rest).toBe("noAccess");

    const direct = tokenBlock("gitea", needs("gitea", "direct"));
    expect(terms(direct, "gitea")).toEqual([
      "user: Read",
      "repository: Read and write",
      "issue: Read and write",
    ]);
    expect(direct.role).toBe("write");

    const orchestrator = tokenBlock("gitea", needs("gitea", "orchestrator"));
    // #978: organisations' repositories need their own category, marked as only for that.
    expect(terms(orchestrator, "gitea")).toEqual([
      ...terms(direct, "gitea"),
      "organization: Read and write",
    ]);
    expect(reasons(orchestrator, "gitea", "organization")).toEqual(["rights.forManageRepos"]);
    expect(orchestrator.role).toBe("admin");
    expect(reasons(orchestrator, "gitea", "repository")).toEqual([
      "settings.permReasonGiteaRepo",
      "rights.forPush",
      "rights.forMerge",
      "rights.forRepoSettings",
      "rights.forStatuses",
    ]);
    expect(reasons(orchestrator, "gitea", "issue")).toEqual([
      "settings.permReasonGiteaIssue",
      "rights.forLabels",
      "rights.forIssues",
    ]);
    // The core's scope names stay behind the rows, for marking what the forge reports missing.
    const repository = orchestrator.sets[0]?.rows.find((r) => r.id === "repository");
    expect(repository?.scopes).toEqual(["read:repository", "write:repository"]);
  });

  it("GitHub: classic scopes once each, fine-grained permissions per category", () => {
    const questions = tokenBlock("github", needs("github", null));
    expect(terms(questions, "github-classic")).toEqual(["repo", "read:user"]);
    expect(terms(questions, "github-fine")).toEqual([
      "Metadata: Read-only",
      "Issues: Read and write",
    ]);

    const direct = tokenBlock("github", needs("github", "direct"));
    expect(terms(direct, "github-classic")).toEqual(["repo", "read:user"]);
    expect(terms(direct, "github-fine")).toEqual([
      "Metadata: Read-only",
      "Issues: Read and write",
      "Contents: Read and write",
    ]);

    const orchestrator = tokenBlock("github", needs("github", "orchestrator"));
    // `repo` already grants commit statuses: no separate `repo:status` row. Deleting needs
    // `delete_repo` (#978), marked as only for creating or deleting repositories.
    expect(terms(orchestrator, "github-classic")).toEqual(["repo", "read:user", "delete_repo"]);
    expect(reasons(orchestrator, "github-classic", "delete_repo")).toEqual([
      "rights.forManageReposGithub",
    ]);
    expect(reasons(orchestrator, "github-fine", "Administration")).toEqual([
      "rights.forRepoSettings",
      "rights.forManageReposGithub",
    ]);
    expect(reasons(orchestrator, "github-classic", "repo")).toContain("rights.forStatuses");
    expect(terms(orchestrator, "github-fine")).toEqual([
      "Metadata: Read-only",
      "Issues: Read and write",
      "Contents: Read and write",
      "Pull requests: Read and write",
      "Administration: Read and write",
      "Commit statuses: Read and write",
    ]);
    expect(orchestrator.sets.map((s) => s.rest)).toEqual(["unticked", "noAccess"]);
    expect(orchestrator.role).toBe("admin");
  });

  it("GitLab: api covers every mode; the role grows in GitLab's own names", () => {
    for (const mode of [null, "direct", "orchestrator"] as const) {
      const block = tokenBlock("gitlab", needs("gitlab", mode));
      expect(terms(block, "gitlab")).toEqual(["api"]);
      expect(block.sets[0]?.rest).toBe("unticked");
    }
    expect(ROLE_TERM.gitlab[tokenBlock("gitlab", []).role]).toBe("Reporter");
    expect(ROLE_TERM.gitlab[tokenBlock("gitlab", needs("gitlab", "direct")).role]).toBe(
      "Developer",
    );
    expect(ROLE_TERM.gitlab[tokenBlock("gitlab", needs("gitlab", "orchestrator")).role]).toBe(
      "Maintainer",
    );
  });

  it("optional rights never raise the role", () => {
    const optionalOnly = needs("gitea", "orchestrator").filter((n) => n.optional);
    expect(optionalOnly.length).toBe(1);
    expect(tokenBlock("gitea", optionalOnly).role).toBe("read");
  });

  it("never lists a category twice", () => {
    for (const kind of ["gitea", "github", "gitlab"] as const) {
      for (const mode of [null, "direct", "orchestrator"] as const) {
        for (const set of tokenBlock(kind, needs(kind, mode)).sets) {
          const ids = set.rows.map((r) => r.id);
          expect(new Set(ids).size).toBe(ids.length);
        }
      }
    }
  });
});

describe("marking what the forge reports missing (#732)", () => {
  it("marks the rows behind the missing scopes", () => {
    const block = tokenBlock("gitea", needs("gitea", "orchestrator"));
    const gaps = blockGaps(block, ["read:issue"]);
    expect([...gaps.rows]).toEqual(["gitea/issue"]);
    expect(gaps.unmatched).toEqual([]);
    expect(terms(onlyGaps(block, gaps), "gitea")).toEqual(["issue: Read and write"]);
  });

  it("lets a marked row cover a forge's alias, and keeps unknown scopes", () => {
    const gitlab = tokenBlock("gitlab", []);
    expect(blockGaps(gitlab, ["read_api", "api"]).unmatched).toEqual([]);
    const gitea = tokenBlock("gitea", []);
    const unknown = blockGaps(gitea, ["write:package"]);
    expect(unknown.rows.size).toBe(0);
    expect(unknown.unmatched).toEqual(["write:package"]);
  });

  it("marks both kinds of GitHub token when repo is missing", () => {
    const block = tokenBlock("github", needs("github", "direct"));
    const gaps = blockGaps(block, ["repo"]);
    const classic = block.sets[0];
    const repo = classic?.rows[0];
    expect(repo !== undefined && gaps.rows.has(rowKey("github-classic", repo))).toBe(true);
    expect(gaps.rows.has("github-fine/Issues")).toBe(true);
  });
});

describe("the confirmation covers the confirmed mode and less (#732)", () => {
  it("compares the modes by what they need", () => {
    expect(confirmCovers(null, "questions")).toBe(false);
    expect(confirmCovers("direct", "questions")).toBe(true);
    expect(confirmCovers("direct", "direct")).toBe(true);
    expect(confirmCovers("direct", "orchestrator")).toBe(false);
    expect(confirmCovers("orchestrator", "direct")).toBe(true);
  });
});
