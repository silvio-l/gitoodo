import { describe, expect, it } from "vitest";
import type { FolderCheck, SetupPlan } from "../../core/api";
import {
  ciBlocked,
  folderBlocks,
  folderFills,
  fullName,
  nameProblem,
  ownerProblem,
  planErrorKey,
  planLines,
  refusalKey,
  resultLines,
  resultSummary,
  stepErrorKey,
} from "./setupFlow";

const missing: SetupPlan = {
  repo_exists: false,
  steps: [{ kind: "create-repo", detail: "me/app" }],
  skipped: [],
};

const existing: SetupPlan = {
  repo_exists: true,
  steps: [{ kind: "labels", detail: "agent-ready, blocked" }],
  skipped: [
    { kind: "protect-base", reason: "denied" },
    { kind: "ci-workflow", reason: "no-ci" },
  ],
};

describe("repo setup view model", () => {
  it("shows a new repo's creation and what follows it, with or without CI", () => {
    const lines = planLines(missing, false);
    expect(lines.map((l) => [l.kind, l.tone])).toEqual([
      ["create-repo", "create"],
      ["merge-style", "after"],
      ["delete-branch-after-merge", "after"],
      // Without CI no job reports the gate check, so it is not required either.
      ["protect-base", "after"],
      ["labels", "after"],
      ["test-guidance", "after"],
    ]);
    expect(lines[0]?.detail).toBe("me/app");
    const withCi = planLines(missing, true).map((l) => l.kind);
    expect(withCi.indexOf("ci-workflow")).toBeLessThan(withCi.indexOf("require-gate-check"));
  });

  it("gives a separate merge account write access after the new repo's settings", () => {
    const withWorker: SetupPlan = {
      ...missing,
      steps: [...missing.steps, { kind: "worker-access", detail: "gitoodo-worker" }],
    };
    const lines = planLines(withWorker, false);
    expect(lines.at(-1)).toMatchObject({
      kind: "worker-access",
      tone: "after",
      detail: "gitoodo-worker",
    });
    expect(lines.filter((l) => l.kind === "worker-access")).toHaveLength(1);
    // Without a separate merge account the plan names no such step.
    expect(planLines(missing, true).map((l) => l.kind)).not.toContain("worker-access");
  });

  it("names a pending invitation and a missing way to give access", () => {
    expect(stepErrorKey("accept_invitation")).toBe("projectSetup.errAcceptInvitation");
    expect(stepErrorKey("unsupported")).toBe("projectSetup.skipUnsupported");
  });

  it("shows an existing repo's steps as changes, then the skipped items with their reason", () => {
    const lines = planLines(existing, true);
    expect(lines.map((l) => [l.kind, l.tone, l.detail, l.reason])).toEqual([
      ["labels", "change", "agent-ready, blocked", null],
      ["protect-base", "skipped", null, "denied"],
      ["ci-workflow", "skipped", null, "no-ci"],
    ]);
  });

  it("reports each result with its error and missing permission, and counts the done ones", () => {
    const results = [
      { kind: "create-repo", done: true, error: null, missing_permission: null },
      {
        kind: "protect-base",
        done: false,
        error: "forbidden",
        missing_permission: "administration: write",
      },
    ] as const;
    expect(resultLines(results).map((l) => [l.tone, l.error, l.missingPermission])).toEqual([
      ["done", null, null],
      ["failed", "forbidden", "administration: write"],
    ]);
    expect(resultSummary(results)).toEqual({ done: 1, total: 2 });
  });

  it("shows a step left out on purpose with its reason, neither done nor failed", () => {
    const results = [
      { kind: "labels", done: true, error: null, missing_permission: null },
      {
        kind: "ci-workflow",
        done: false,
        error: "forbidden",
        missing_permission: "write:repository",
      },
      {
        kind: "require-gate-check",
        done: false,
        error: null,
        missing_permission: null,
        skipped: "workflow-failed",
      },
    ] as const;
    expect(resultLines(results).map((l) => [l.kind, l.tone, l.reason])).toEqual([
      ["labels", "done", null],
      ["ci-workflow", "failed", null],
      ["require-gate-check", "skipped", "workflow-failed"],
    ]);
    expect(resultSummary(results)).toEqual({ done: 1, total: 2 });
    // Only skips: nothing failed, nothing to rerun.
    expect(resultSummary([results[0], results[2]])).toEqual({ done: 1, total: 1 });
  });

  it("carries the workflow's pull request and the forge pages of failed or left-out steps", () => {
    const plan: SetupPlan = {
      repo_exists: true,
      steps: [{ kind: "ci-workflow", detail: ".forgejo/workflows/gate.yml", via_pull: true }],
      skipped: [
        { kind: "require-gate-check", reason: "workflow-pull" },
        { kind: "lock-base", reason: "unsupported", url: "https://forge/o/r/settings/branches" },
      ],
    };
    expect(planLines(plan, true).map((l) => [l.kind, l.viaPull, l.url])).toEqual([
      ["ci-workflow", true, null],
      ["require-gate-check", false, null],
      ["lock-base", false, "https://forge/o/r/settings/branches"],
    ]);
    const pull = { number: 75, url: "https://forge/o/r/pulls/75" };
    const results = [
      { kind: "ci-workflow", done: true, error: null, missing_permission: null, pull },
      {
        kind: "labels",
        done: false,
        error: "forbidden",
        missing_permission: "write:issue",
        settings_url: "https://forge/o/r/labels",
      },
      {
        kind: "merge-style",
        done: true,
        error: null,
        missing_permission: null,
        settings_url: "https://forge/o/r/settings",
      },
    ] as const;
    expect(resultLines(results).map((l) => [l.tone, l.pull, l.url])).toEqual([
      ["done", pull, pull.url],
      ["failed", null, "https://forge/o/r/labels"],
      // A done step needs no page.
      ["done", null, null],
    ]);
  });

  it("names why the CI workflow is unavailable", () => {
    expect(ciBlocked(existing)).toBe("no-ci");
    expect(ciBlocked(missing)).toBeNull();
    expect(ciBlocked(null)).toBeNull();
  });

  it("checks names and owners like the backend does", () => {
    expect(nameProblem("my-app_2.0")).toBeNull();
    expect(nameProblem("")).toBe("empty");
    expect(nameProblem("a b")).toBe("invalid");
    expect(nameProblem("..")).toBe("invalid");
    expect(nameProblem("ä")).toBe("invalid");
    expect(nameProblem("a".repeat(101))).toBe("too-long");
    expect(ownerProblem("team/sub")).toBeNull();
    expect(ownerProblem(" ")).toBe("empty");
    expect(ownerProblem("team//sub")).toBe("invalid");
    expect(fullName(" team ", " app ")).toBe("team/app");
  });

  it("maps error kinds to texts, with a fallback for unknown ones", () => {
    expect(stepErrorKey("forbidden")).toBe("projectSetup.errForbidden");
    expect(stepErrorKey("something-new")).toBe("projectSetup.errFailed");
    expect(stepErrorKey(null)).toBe("projectSetup.errFailed");
    expect(planErrorKey("not_found", "adopt")).toBe("projectSetup.errRepoNotFound");
    expect(planErrorKey("not_found", "new")).toBe("projectSetup.errOwnerNotFound");
    expect(planErrorKey("forge_failure", "new")).toBe("projectSetup.errInvalidName");
    expect(planErrorKey("keychain", "adopt")).toBe("projectSetup.errFailed");
  });

  describe("a new project's folder (#1653)", () => {
    const withFolder: SetupPlan = {
      repo_exists: false,
      steps: [
        { kind: "create-repo", detail: "me/app" },
        { kind: "local-copy", detail: "/p/app" },
        { kind: "activate", detail: "paused" },
      ],
      skipped: [{ kind: "ci-workflow", reason: "no-ci" }],
    };
    const publish = (over: Partial<Extract<FolderCheck, { kind: "publish" }>> = {}) =>
      ({
        state: "checked",
        check: {
          kind: "publish",
          init: true,
          commit: true,
          files: 3,
          gitignore: true,
          secrets: [],
          large: [],
          uncommitted: false,
          branch: null,
          ...over,
        },
      }) as const;

    it("pushes a folder with files right after the creation, clones an empty one at the end", () => {
      const kinds = (fills: boolean) => planLines(withFolder, false, fills).map((l) => l.kind);
      expect(kinds(true).slice(0, 2)).toEqual(["create-repo", "local-copy"]);
      expect(kinds(false).slice(-3)).toEqual(["local-copy", "activate", "ci-workflow"]);
      expect(kinds(true).filter((k) => k === "local-copy")).toHaveLength(1);
      const copy = planLines(withFolder, false).find((l) => l.kind === "local-copy");
      expect([copy?.tone, copy?.detail]).toEqual(["after", "/p/app"]);
    });

    it("blocks the run on a refused, unchecked or unconfirmed folder", () => {
      expect(folderBlocks({ state: "none" }, false)).toBe(false);
      expect(folderBlocks({ state: "checking" }, false)).toBe(true);
      expect(folderBlocks({ state: "failed" }, true)).toBe(true);
      expect(folderBlocks({ state: "checked", check: { kind: "clone" } }, false)).toBe(false);
      expect(
        folderBlocks(
          { state: "checked", check: { kind: "refused", reason: "foreign", detail: "x" } },
          true,
        ),
      ).toBe(true);
      expect(folderBlocks(publish(), false)).toBe(false);
      expect(folderBlocks(publish({ secrets: [".env"] }), false)).toBe(true);
      expect(folderBlocks(publish({ secrets: [".env"] }), true)).toBe(false);
      expect(folderFills(publish())).toBe(true);
      expect(folderFills({ state: "checked", check: { kind: "clone" } })).toBe(false);
    });

    it("names local failures and folder refusals", () => {
      expect(stepErrorKey("push_rejected")).toBe("projectSetup.errPushRejected");
      expect(stepErrorKey("folder_secrets")).toBe("projectSetup.errSecrets");
      expect(stepErrorKey("clone_exists")).toBe("projectSetup.errCloneExists");
      expect(refusalKey("inside_repo")).toBe("projectSetup.folderInsideRepo");
      expect(planErrorKey("orchestrator", "new", "folder_refused", "no_files")).toBe(
        "projectSetup.folderNoFiles",
      );
      expect(planErrorKey("orchestrator", "new", "folder_refused", "odd")).toBe(
        "projectSetup.folderRefused",
      );
      expect(planErrorKey("orchestrator", "new", "cli_missing")).toBe("projectSetup.errCliMissing");
    });

    it("carries a failed local step's message and drops it once done", () => {
      const [failed, done] = resultLines([
        {
          kind: "local-copy",
          done: false,
          error: "git_failed",
          missing_permission: null,
          message: "fatal: x",
        },
        { kind: "activate", done: true, error: null, missing_permission: null, message: "x" },
      ]);
      expect(failed?.message).toBe("fatal: x");
      expect(done?.message).toBeNull();
    });
  });
});

describe("branch name of a new repository", () => {
  it("accepts blank (main) and usual names, refuses what the forge refuses", async () => {
    const { branchProblem } = await import("./setupFlow");
    for (const ok of ["", "main", " develop ", "release/1.x", "feat_a-b"]) {
      expect(branchProblem(ok)).toBeNull();
    }
    for (const bad of ["a b", "x..y", "-x", "a/", "a.lock", "a~1", "a:b", "@", "a\tb"]) {
      expect(branchProblem(bad)).toBe("invalid");
    }
  });
});
