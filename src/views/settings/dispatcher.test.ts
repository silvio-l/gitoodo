import { describe, expect, it } from "vitest";
import type { DispatcherForm, FieldError, Problem } from "../../core/api";
import {
  applyNote,
  errorsByField,
  hiddenErrors,
  leaveBlock,
  errorsAfter,
  formWith,
  shownAfter,
  ownFolder,
  problemText,
  quietListed,
  showsProgram,
  withoutField,
  withoutLogin,
} from "./dispatcher";
import type { AgentRow } from "../../core/agent";

describe("trusted authors that no longer act (#943)", () => {
  it("lists only the entries still in the field and removes one on request", () => {
    expect(quietListed("maik, @Old-Agent; eva", ["old-agent", "gone"])).toEqual(["Old-Agent"]);
    expect(quietListed("", ["old-agent"])).toEqual([]);
    expect(withoutLogin("maik, @Old-Agent; eva", "old-agent")).toBe("maik, eva");
    expect(withoutLogin("old-agent", "OLD-AGENT")).toBe("");
  });
});

const form: DispatcherForm = {
  max_workers: "2",
  clone_root: "~/src",
  worktree_root: "~/wt",
  merge_method: "fast-forward",
  repo_merge_methods: [],
  claude_code_program: "",
  codex_program: "",
  gemini_program: "",
  trusted_authors: "alice, bob",
  usage_threshold_percent: "90",
};

// The shapes the core sends (`problems_serialize_for_the_app` in dispatch_settings.rs).
const errors: FieldError[] = [
  { field: "max_workers", problem: { kind: "at_least", min: 1 } },
  { field: "usage_threshold_percent", problem: { kind: "range", min: 1, max: 100 } },
  { field: "max_workers", problem: { kind: "number" } },
  { field: "cores_per_worker", problem: { kind: "at_least", min: 1 } },
  { field: "trusted_authors", problem: { kind: "login", login: "-evil" } },
];

describe("dispatcher settings contract", () => {
  it("passes the core's limits and the refused login to the text", () => {
    const cases: [Problem, Record<string, string | number>][] = [
      [{ kind: "empty" }, {}],
      [
        { kind: "range", min: 1, max: 100 },
        { min: 1, max: 100 },
      ],
      [{ kind: "at_least", min: 60 }, { min: 60 }],
      [{ kind: "login", login: "-evil" }, { login: "-evil" }],
    ];
    for (const [problem, params] of cases) {
      expect(problemText(problem).params).toEqual(params);
    }
    const kinds: Problem["kind"][] = [
      "empty",
      "control",
      "number",
      "branch_name",
      "slug",
      "login",
      "at_least",
      "range",
    ];
    const keys = kinds.map((kind) => problemText({ kind, min: 1, max: 2, login: "x" }));
    expect(new Set(keys.map((k) => k.key)).size).toBe(kinds.length);
  });

  it("shows the first refusal per form field and reports the rest apart", () => {
    expect(errorsByField(errors)).toEqual({
      max_workers: { kind: "at_least", min: 1 },
      usage_threshold_percent: { kind: "range", min: 1, max: 100 },
      trusted_authors: { kind: "login", login: "-evil" },
    });
    expect(hiddenErrors(errors).map((e) => e.field)).toEqual(["cores_per_worker"]);
    expect(withoutField(errors, "max_workers").map((e) => e.field)).toEqual([
      "usage_threshold_percent",
      "cores_per_worker",
      "trusted_authors",
    ]);
  });

  it("saves one field on the stored form and keeps per-repo styles (#935, #926)", () => {
    const repo = { account_id: "a", repo: "o/r", merge_method: "squash" } as const;
    const stored = { ...form, repo_merge_methods: [repo] };
    const sent = formWith(stored, "max_workers", "6");
    expect(sent.max_workers).toBe("6");
    expect(sent.trusted_authors).toBe(form.trusted_authors);
    // An empty list keeps every repository's own style in the core.
    expect(sent.repo_merge_methods).toEqual([]);
    expect(formWith(stored, "projects_folders", ["~/src"]).projects_folders).toEqual(["~/src"]);
  });

  it("shows the stored form after a save, except fields still being typed", () => {
    const stored = { ...form, max_workers: "4", clone_root: "~/a" };
    const draft = { ...form, max_workers: "4x", clone_root: "~/b" };
    const shown = shownAfter(stored, draft, new Set(["max_workers"] as const));
    expect(shown.max_workers).toBe("4x");
    expect(shown.clone_root).toBe("~/a");
    expect(shownAfter(stored, draft, new Set())).toEqual(stored);
  });

  it("replaces only the saved field's refusals", () => {
    const number = { kind: "number" } as const;
    const current = [
      { field: "max_workers", problem: number },
      { field: "usage_threshold_percent", problem: number },
      { field: "branch_prefix", problem: number },
    ] as const;
    expect(errorsAfter(current, "max_workers", []).map((e) => e.field)).toEqual([
      "usage_threshold_percent",
    ]);
    const again = errorsAfter(current, "max_workers", [{ field: "max_workers", problem: number }]);
    expect(again.map((e) => e.field)).toEqual(["usage_threshold_percent", "max_workers"]);
  });

  it("says when a saved change applies", () => {
    expect(applyNote("running")).not.toBe(applyNote("offline"));
    expect(applyNote("unsupported")).toBeNull();
    expect(applyNote(null)).toBeNull();
  });
});

describe("clone folder (#735)", () => {
  it("warns about a folder of the user's own, not about Gitoodo's", () => {
    expect(ownFolder("~/Developer/repos")).toBe(true);
    expect(ownFolder("~/gitoodo/repos")).toBe(false);
    expect(ownFolder("~/gitoodo/repos/")).toBe(false);
    expect(ownFolder("~/gitoodoX")).toBe(true);
    expect(ownFolder("  ")).toBe(false);
  });

  it("words an overlapping worktree folder", () => {
    expect(problemText({ kind: "overlap" }).key).toBe("settings.dispatcherOverlap");
  });
});

describe("agent programs (#963)", () => {
  const missing = (kind: AgentRow["kind"]): AgentRow => ({
    kind,
    state: "not_installed",
    version: null,
    fix: "npm install -g x",
  });
  const ready = (kind: AgentRow["kind"]): AgentRow => ({
    kind,
    state: "ready",
    version: "1",
    fix: null,
  });

  it("offers a path only for a used agent that was not found, or one already set", () => {
    const used = new Set(["claude_code"] as const);
    expect(showsProgram("claude_code", used, ready("claude_code"), form)).toBe(false);
    expect(showsProgram("claude_code", used, missing("claude_code"), form)).toBe(true);
    // Not found, but no worker starts on it: nothing to do.
    expect(showsProgram("gemini", used, missing("gemini"), form)).toBe(false);
    // Unknown (the check has not answered yet): no field.
    expect(showsProgram("claude_code", used, undefined, form)).toBe(false);
    const set = { ...form, codex_program: "/opt/codex" };
    expect(showsProgram("codex", used, ready("codex"), set)).toBe(true);
  });
});

describe("leaving the page with an unsaved edit (#1321)", () => {
  const refused: FieldError[] = [{ field: "max_workers", problem: { kind: "number" } }];

  it("goes back freely once every change is stored", () => {
    expect(leaveBlock([], new Set(), "saved")).toBeNull();
    expect(leaveBlock([], new Set(), "idle")).toBeNull();
  });

  it("asks while a typed value was refused", () => {
    expect(leaveBlock(refused, new Set(["max_workers"]), "saved")).toBe("refused");
  });

  it("does not ask for a refusal of a field that holds no typed text", () => {
    expect(leaveBlock(refused, new Set(), "saved")).toBeNull();
  });

  it("asks while a failed save waits for another try", () => {
    expect(leaveBlock([], new Set(), "failed")).toBe("failed");
  });
});
