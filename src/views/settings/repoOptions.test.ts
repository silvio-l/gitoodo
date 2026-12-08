import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { RepoContext, RepoOptions } from "../../core/api";
import { LANGS, tIn } from "../../i18n";
import { handlers } from "../../platform/browser";
import { forgeLanguageOptions, Switch } from "./GeneralPages";
import { FollowUpSwitches, mcpServerNames, SuggestedWorktreeFiles } from "./RepoOptions";
import { REPO_RULES } from "./repoState";

const call = (command: string, args: Record<string, unknown>) => {
  const handler = handlers[command];
  if (handler === undefined) throw new Error(`no demo handler for ${command}`);
  return handler(args) as RepoOptions;
};

describe("worker follow-ups setting (spec 8.3)", () => {
  it("is on by default and round-trips per repository", () => {
    const repo = { account: "acc", repo: "o/follow-ups" };
    expect(call("repo_options", repo).worker_follow_ups).toBe(true);
    expect(call("set_repo_worker_follow_ups", { ...repo, allowed: false }).worker_follow_ups).toBe(
      false,
    );
    expect(call("repo_options", repo).worker_follow_ups).toBe(false);
    expect(call("repo_options", { account: "acc", repo: "o/other" }).worker_follow_ups).toBe(true);
    expect(call("set_repo_worker_follow_ups", { ...repo, allowed: true }).worker_follow_ups).toBe(
      true,
    );
  });

  it("leaves the other options alone when it is stored", () => {
    const repo = { account: "acc", repo: "o/guarded" };
    call("set_repo_worker_permissions", { ...repo, permissions: "guarded" });
    const stored = call("set_repo_worker_follow_ups", { ...repo, allowed: false });
    expect(stored.worker_permissions).toBe("guarded");
    expect(call("repo_options", repo).worker_permissions).toBe("guarded");
  });

  it("has its own label and hint in every language", () => {
    const labels = new Set<string>();
    for (const language of LANGS) {
      const label = tIn(language, "repoDetail.workerFollowUpsLabel");
      const hint = tIn(language, "repoDetail.workerFollowUpsHint");
      expect(label).not.toBe("repoDetail.workerFollowUpsLabel");
      expect(hint.length).toBeGreaterThan(label.length);
      expect(label).not.toBe(tIn(language, "repoDetail.workerGuardLabel"));
      labels.add(label);
    }
    expect(labels.size).toBe(LANGS.length);
  });

  it("renders as a described switch", () => {
    const html = renderToStaticMarkup(
      createElement(Switch, {
        testId: "opts-worker-follow-ups",
        label: tIn("en", "repoDetail.workerFollowUpsLabel"),
        hint: tIn("en", "repoDetail.workerFollowUpsHint"),
        checked: true,
        disabled: false,
        onChange: () => undefined,
      }),
    );
    expect(html).toContain('role="switch"');
    expect(html).toContain("checked");
    expect(html).toContain("Workers may propose follow-up issues");
    expect(html).toContain('aria-describedby="opts-worker-follow-ups-hint"');
  });
});

describe("worker sub-agents setting (#952)", () => {
  it("is off by default and round-trips per repository", () => {
    const repo = { account: "acc", repo: "o/sub-agents" };
    expect(call("repo_options", repo).worker_sub_agents).toBe(false);
    expect(call("set_repo_worker_sub_agents", { ...repo, allowed: true }).worker_sub_agents).toBe(
      true,
    );
    expect(call("repo_options", repo).worker_sub_agents).toBe(true);
    expect(call("repo_options", { account: "acc", repo: "o/other" }).worker_sub_agents).toBe(false);
    expect(call("set_repo_worker_sub_agents", { ...repo, allowed: false }).worker_sub_agents).toBe(
      false,
    );
  });

  it("leaves the other options alone when it is stored", () => {
    const repo = { account: "acc", repo: "o/sub-agents-guarded" };
    call("set_repo_worker_permissions", { ...repo, permissions: "guarded" });
    call("set_repo_worker_follow_ups", { ...repo, allowed: false });
    const stored = call("set_repo_worker_sub_agents", { ...repo, allowed: true });
    expect(stored.worker_permissions).toBe("guarded");
    expect(stored.worker_follow_ups).toBe(false);
    expect(call("set_repo_worker_follow_ups", { ...repo, allowed: true }).worker_sub_agents).toBe(
      true,
    );
  });

  it("has its own label and hint in every language", () => {
    const labels = new Set<string>();
    for (const language of LANGS) {
      const label = tIn(language, "repoDetail.workerSubAgentsLabel");
      const hint = tIn(language, "repoDetail.workerSubAgentsHint");
      expect(label).not.toBe("repoDetail.workerSubAgentsLabel");
      expect(hint).not.toBe("repoDetail.workerSubAgentsHint");
      expect(hint.length).toBeGreaterThan(label.length);
      expect(hint).toContain("Claude Code");
      // Says why Gemini CLI is not among the agents it switches off (#963).
      expect(hint).toContain("Gemini CLI");
      expect(label).not.toBe(tIn(language, "repoDetail.workerFollowUpsLabel"));
      labels.add(label);
    }
    expect(labels.size).toBe(LANGS.length);
  });
});

describe("MCP servers for workers", () => {
  it("allows none by default and round-trips the named servers per repository", () => {
    const repo = { account: "acc", repo: "o/mcp" };
    expect(call("repo_options", repo).worker_mcp_servers).toEqual([]);
    const stored = call("set_repo_worker_mcp_servers", {
      ...repo,
      servers: [" docs ", "db", "docs"],
    });
    expect(stored.worker_mcp_servers).toEqual(["docs", "db"]);
    expect(call("repo_options", repo).worker_mcp_servers).toEqual(["docs", "db"]);
    expect(call("repo_options", { account: "acc", repo: "o/other" }).worker_mcp_servers).toEqual(
      [],
    );
    expect(() => call("set_repo_worker_mcp_servers", { ...repo, servers: ["a b"] })).toThrow();
    expect(call("repo_options", repo).worker_mcp_servers).toEqual(["docs", "db"]);
    expect(
      call("set_repo_worker_mcp_servers", { ...repo, servers: [] }).worker_mcp_servers,
    ).toEqual([]);
  });

  it("reads names separated by commas or blanks, each once", () => {
    expect(mcpServerNames("")).toEqual([]);
    expect(mcpServerNames(" docs, db  docs,\tissue-tracker ")).toEqual([
      "docs",
      "db",
      "issue-tracker",
    ]);
  });

  it("has its own label, placeholder and hint in every language", () => {
    const labels = new Set<string>();
    for (const language of LANGS) {
      const label = tIn(language, "repoDetail.workerMcpServersLabel");
      const none = tIn(language, "repoDetail.workerMcpServersNone");
      const hint = tIn(language, "repoDetail.workerMcpServersHint");
      expect(label).toContain("MCP");
      expect(none).not.toBe("repoDetail.workerMcpServersNone");
      expect(hint).toContain("MCP");
      expect(hint.length).toBeGreaterThan(label.length);
      labels.add(label);
    }
    expect(labels.size).toBe(LANGS.length);
  });
});

describe("files for every worker (#1583)", () => {
  it("stores paths inside the repository, cleaned and each once", () => {
    const repo = { account: "acc", repo: "o/worktree-files" };
    expect(call("repo_options", repo).worktree_files).toEqual([]);
    const stored = call("set_repo_worktree_files", {
      ...repo,
      paths: [" ./.env ", "fixtures/", ".env"],
    });
    expect(stored.worktree_files).toEqual([".env", "fixtures"]);
    for (const bad of ["/etc/hosts", "../x", "data/*.csv", "~/.ssh/id"]) {
      expect(() => call("set_repo_worktree_files", { ...repo, paths: [bad] })).toThrow();
    }
    expect(call("repo_options", repo).worktree_files).toEqual([".env", "fixtures"]);
    expect(call("set_repo_worktree_files", { ...repo, paths: [] }).worktree_files).toEqual([]);
  });

  it("has its own label, placeholder and a short hint with the size in every language", () => {
    const labels = new Set<string>();
    for (const language of LANGS) {
      const label = tIn(language, "repoDetail.worktreeFilesLabel");
      const none = tIn(language, "repoDetail.worktreeFilesNone");
      const hint = tIn(language, "repoDetail.worktreeFilesHint");
      expect(none).not.toBe("repoDetail.worktreeFilesNone");
      expect(hint).toContain("1 GiB");
      expect(hint).toContain(".env");
      expect(hint.length).toBeLessThan(260);
      labels.add(label);
    }
    expect(labels.size).toBe(LANGS.length);
  });
});

describe("files workers most likely need (#2542)", () => {
  it("names them with one button to release them, and nothing without any", () => {
    const props = { testId: "w", onAdd: () => undefined };
    expect(
      renderToStaticMarkup(createElement(SuggestedWorktreeFiles, { ...props, paths: [] })),
    ).toBe("");
    const html = renderToStaticMarkup(
      createElement(SuggestedWorktreeFiles, { ...props, paths: ["ha/local-secrets.env"] }),
    );
    expect(html).toContain("ha/local-secrets.env");
    expect(html).toContain('data-testid="w-worktree-suggest-add"');
    expect(html).toContain('role="status"');
  });

  it("has the text with the paths and the button in every language", () => {
    for (const language of LANGS) {
      const text = tIn(language, "repoDetail.worktreeFilesSuggested");
      const add = tIn(language, "repoDetail.worktreeFilesSuggestedAdd");
      expect(text).toContain("{paths}");
      expect(add).not.toBe("repoDetail.worktreeFilesSuggestedAdd");
    }
  });

  it("suggests nothing in the browser demo, which has no working copy", () => {
    expect(handlers["repo_worktree_files_suggested"]?.({ account: "a", repo: "o/r" })).toBeNull();
  });
});

describe("language on the forge per repository (#980)", () => {
  it("follows the app setting by default and round-trips per repository", () => {
    const repo = { account: "acc", repo: "o/forge-language" };
    expect(call("repo_options", repo).forge_language).toBeNull();
    expect(call("set_repo_forge_language", { ...repo, language: "issue" }).forge_language).toBe(
      "issue",
    );
    expect(call("repo_options", repo).forge_language).toBe("issue");
    expect(call("repo_options", { account: "acc", repo: "o/other" }).forge_language).toBeNull();
    // Other options are kept when it is stored.
    call("set_repo_worker_sub_agents", { ...repo, allowed: true });
    expect(call("repo_options", repo).forge_language).toBe("issue");
    expect(call("set_repo_forge_language", { ...repo, language: null }).forge_language).toBeNull();
  });

  it("resolves a fixed repo language, else the app language", () => {
    const repo = { account: "acc", repo: "o/fixed-language", text: "Title" };
    const locale = (args: Record<string, unknown>) => handlers["forge_locale"]?.(args);
    expect(locale(repo)).toBe("en");
    call("set_repo_forge_language", { ...repo, language: "zh-Hans" });
    expect(locale(repo)).toBe("zh-Hans");
    call("set_repo_forge_language", { ...repo, language: "issue" });
    expect(locale(repo)).toBe("en");
  });

  it("offers the app, the issue and all six languages, English first", () => {
    const values = forgeLanguageOptions().map((o) => o.value);
    expect(values).toEqual(["app", "issue", "en", ...LANGS.filter((l) => l !== "en")]);
  });

  it("has its texts in every language", () => {
    for (const language of LANGS) {
      for (const key of [
        "settings.forgeLanguage",
        "settings.forgeLanguageHint",
        "repoDetail.forgeLanguageHint",
        "repoDetail.forgeLanguageDefault",
      ] as const) {
        expect(tIn(language, key)).not.toBe(key);
      }
      expect(tIn(language, "repoDetail.forgeLanguageDefault")).toContain("{language}");
      if (language !== "en") {
        expect(tIn(language, "settings.forgeLanguageHint")).not.toBe(
          tIn("en", "settings.forgeLanguageHint"),
        );
      }
    }
  });
});

describe("approval of worker follow-ups", () => {
  const render = (saved: { worker_follow_ups: boolean; follow_up_approval?: boolean }) =>
    renderToStaticMarkup(
      createElement(FollowUpSwitches, {
        testId: "opts",
        saved,
        onFollowUps: () => undefined,
        onApproval: () => undefined,
      }),
    );

  it("is off by default and round-trips per repository", () => {
    const repo = { account: "acc", repo: "o/approval" };
    expect(call("repo_options", repo).follow_up_approval).toBe(false);
    expect(call("set_repo_follow_up_approval", { ...repo, approve: true }).follow_up_approval).toBe(
      true,
    );
    expect(call("repo_options", repo).follow_up_approval).toBe(true);
    expect(call("repo_options", { account: "acc", repo: "o/other" }).follow_up_approval).toBe(
      false,
    );
    const back = call("set_repo_follow_up_approval", { ...repo, approve: false });
    expect(back.follow_up_approval).toBe(false);
    expect(back.worker_follow_ups).toBe(true);
  });

  it("sits right under the follow-up switch and only while that one is on", () => {
    const html = render({ worker_follow_ups: true, follow_up_approval: false });
    const followUps = html.indexOf('data-testid="opts-worker-follow-ups"');
    const approval = html.indexOf('data-testid="opts-follow-up-approval"');
    expect(followUps).toBeGreaterThanOrEqual(0);
    expect(approval).toBeGreaterThan(followUps);
    expect(html).toContain('class="repo-options__sub"');
    expect(html).toContain("Approve each follow-up before it is worked on");
    expect(render({ worker_follow_ups: false, follow_up_approval: true })).not.toContain(
      "opts-follow-up-approval",
    );
  });

  it("names the wait in the follow-up hint only while approval is on", () => {
    const wait = "waits for your approval";
    expect(render({ worker_follow_ups: true, follow_up_approval: false })).not.toContain(wait);
    expect(render({ worker_follow_ups: true, follow_up_approval: true })).toContain(wait);
    for (const language of LANGS) {
      const plain = tIn(language, "repoDetail.workerFollowUpsHint");
      expect(plain).not.toBe(tIn(language, "repoDetail.workerFollowUpsHintApproval"));
      expect(tIn(language, "repoSettings.followUpApprovalHint")).not.toBe(
        "repoSettings.followUpApprovalHint",
      );
      expect(tIn(language, "repoSettings.followUpDefaultLabel")).not.toBe(
        "repoSettings.followUpDefaultLabel",
      );
    }
    expect(tIn("en", "repoDetail.workerFollowUpsHint")).not.toContain(wait);
    expect(tIn("en", "repoSettings.followUpApprovalHint")).toContain(
      "Waiting follow-ups are released too",
    );
  });

  it("is no longer one of the generic autopilot rules", () => {
    expect(REPO_RULES as readonly string[]).not.toContain("follow_up_approval");
  });

  it("takes the default for repositories without their own choice from the dispatcher form", () => {
    const settings = handlers["dispatcher_settings"]?.({}) as {
      form: { follow_up_approval?: boolean };
    };
    expect(settings.form.follow_up_approval).toBe(false);
  });
});

describe("context optimisation setting (#2241)", () => {
  it("is on by default and round-trips per repository", () => {
    const repo = { account: "acc", repo: "o/context" };
    expect(call("repo_options", repo).context_optimization).toBe(true);
    expect(call("set_repo_context_optimization", { ...repo, on: false }).context_optimization).toBe(
      false,
    );
    expect(call("repo_options", repo).context_optimization).toBe(false);
    expect(call("repo_options", { account: "acc", repo: "o/other" }).context_optimization).toBe(
      true,
    );
    call("set_repo_context_optimization", { ...repo, on: true });
  });

  it("shows the token count of the demo's context files and a requested run", () => {
    const repo = { account: "acc", repo: "o/context-size" };
    const view = handlers["repo_context"]?.({ ...repo, refresh: false }) as RepoContext;
    expect(view.size?.tokens).toBe(view.size?.files.reduce((sum, f) => sum + f.tokens, 0));
    expect(view.requested).toBe(false);
    handlers["request_repo_context"]?.(repo);
    expect((handlers["repo_context"]?.({ ...repo, refresh: false }) as RepoContext).requested).toBe(
      true,
    );
  });

  it("has its own label, hint and plural notes in every language", () => {
    const labels = new Set<string>();
    for (const language of LANGS) {
      const label = tIn(language, "repoContext.label");
      expect(label).not.toBe("repoContext.label");
      expect(tIn(language, "repoContext.hint")).toContain("CLAUDE.md");
      labels.add(label);
    }
    expect(labels.size).toBe(LANGS.length);
  });
});
