import { describe, expect, it } from "vitest";
import type { DeleteCheckResult, RemoveOutcome } from "../../core/api";
import {
  blockers,
  causeText,
  confirmMatches,
  confirmPrompt,
  errorText,
  holdReason,
  lineText,
  promptParts,
  renewable,
  toastFocus,
  updateToast,
  type Summary,
  restoresOf,
  summarize,
  totals,
  cleanLocal,
  keptLocal,
  type Choice,
} from "./model";

const ok = (repo: string, forge: "gitea" | "github" | "gitlab" = "github"): DeleteCheckResult => ({
  account: "a1",
  repo,
  forge,
  check: {
    full_name: repo,
    login: "maik",
    missing: [],
    scope_unknown: forge === "gitea",
    scope: "delete_repo",
    restore:
      forge === "gitea" ? "never" : forge === "github" ? "github_ninety_days" : "gitlab_delayed",
    not_found: false,
  },
  error: null,
  worker_account: false,
});

const choice = (over: Partial<Choice>): Choice => ({
  names: ["acme/app"],
  deleteOn: false,
  typed: "",
  checks: null,
  busy: false,
  ...over,
});

describe("removal confirmation", () => {
  it("needs the exact full name for one repo", () => {
    expect(confirmMatches("acme/app", ["acme/app"])).toBe(true);
    expect(confirmMatches(" acme/app ", ["acme/app"])).toBe(true);
    expect(confirmMatches("acme/App", ["acme/app"])).toBe(false);
    expect(confirmMatches("app", ["acme/app"])).toBe(false);
    expect(confirmMatches("löschen", ["acme/app"])).toBe(false);
    expect(confirmMatches("x", [])).toBe(false);
  });

  it("needs the count or the delete word for several", () => {
    const two = ["acme/a", "acme/b"];
    expect(confirmMatches("2", two)).toBe(true);
    expect(confirmMatches("LÖSCHEN", two)).toBe(true);
    expect(confirmMatches("delete", two)).toBe(true);
    expect(confirmMatches("eliminar", two)).toBe(true);
    expect(confirmMatches("3", two)).toBe(false);
    expect(confirmMatches("acme/a", two)).toBe(false);
  });
});

describe("dialog states", () => {
  it("removing only needs no confirmation", () => {
    expect(holdReason(choice({}))).toBeNull();
    expect(holdReason(choice({ busy: true }))).toBe("busy");
  });

  it("deleting waits for the rights check, then the right typed name", () => {
    expect(holdReason(choice({ deleteOn: true }))).toBe("checking");
    const checks = [ok("acme/app")];
    expect(holdReason(choice({ deleteOn: true, checks, typed: "acme/ap" }))).toBe("unconfirmed");
    expect(holdReason(choice({ deleteOn: true, checks, typed: "acme/app" }))).toBeNull();
  });

  it("a missing right blocks and names what is missing", () => {
    const base = ok("acme/app");
    const missing: DeleteCheckResult = {
      ...base,
      check: base.check && {
        ...base.check,
        missing: [
          { kind: "scope", scope: "delete_repo" },
          { kind: "role", role: "admin" },
        ],
      },
    };
    const list = blockers([missing]);
    expect(list).toEqual([
      { kind: "scope", account: "a1", repo: "acme/app", scope: "delete_repo" },
      { kind: "role", account: "a1", repo: "acme/app", role: "admin", login: "maik" },
    ]);
    expect(renewable(list)).toEqual(["a1"]);
    expect(holdReason(choice({ deleteOn: true, checks: [missing], typed: "acme/app" }))).toBe(
      "blocked",
    );
  });

  it("a worker account and an unreachable forge block too", () => {
    const worker = { ...ok("acme/app"), worker_account: true };
    const failed = { ...ok("acme/lib"), check: null, error: "token_rejected" };
    const list = blockers([worker, failed]);
    expect(list.map((b) => b.kind)).toEqual(["worker", "error"]);
    expect(renewable(list)).toEqual(["a1"]);
  });

  it("multi-select lists every forge's trash once and accepts the count", () => {
    const names = ["acme/a", "acme/b", "acme/c"];
    const checks = [ok("acme/a", "gitea"), ok("acme/b", "github"), ok("acme/c", "github")];
    expect(restoresOf(checks, [])).toEqual(["never", "github_ninety_days"]);
    expect(holdReason(choice({ names, deleteOn: true, checks, typed: "3" }))).toBeNull();
    expect(holdReason(choice({ names, deleteOn: true, checks, typed: "acme/a" }))).toBe(
      "unconfirmed",
    );
  });

  it("totals sum running work and worktrees", () => {
    const p = { account: "a1", worker_account: false };
    expect(
      totals([
        { ...p, repo: "a", rule: "active", running: 2, worktrees: 1, copy: null },
        {
          ...p,
          repo: "b",
          rule: null,
          running: 0,
          worktrees: 3,
          copy: { path: "~/dev/b", own: true },
        },
      ]),
    ).toEqual({ running: 2, worktrees: 4, orchestrated: 1, copies: ["~/dev/b"], own: true });
  });

  it("takes the user's own folder only along with a delete on the forge, unless chosen", () => {
    expect(cleanLocal(null, false, false)).toBe(true);
    expect(cleanLocal(null, true, false)).toBe(false);
    expect(cleanLocal(null, true, true)).toBe(true);
    expect(cleanLocal(false, false, true)).toBe(false);
    expect(cleanLocal(true, true, false)).toBe(true);
  });

  it("keeps the files of repos the forge did not delete", () => {
    const targets = [
      { account: "a1", repo: "acme/app" },
      { account: "a1", repo: "acme/lib" },
    ];
    expect(keptLocal(targets, null)).toEqual([]);
    expect(
      keptLocal(targets, [
        { account: "a1", repo: "acme/app", outcome: { result: "deleted", pending: false } },
        { account: "a1", repo: "acme/lib", outcome: { result: "not_found" } },
      ]),
    ).toEqual([{ account: "a1", repo: "acme/lib" }]);
  });
});

describe("result toast", () => {
  const removed: RemoveOutcome = {
    removed: [
      {
        account: "a1",
        repo: "acme/app",
        leases: { by: "dispatcher" },
        worktrees: { removed: 1, kept_unsaved: 1, kept_busy: 0, errors: [] },
      },
    ],
    undo: "remove-1",
    local: "remove-2",
  };

  it("says which folder is in the trash and which stays, and why", () => {
    const s = summarize(["acme/app"], { ...removed, removed: [] }, null, [
      {
        account: "a1",
        repo: "acme/app",
        files: { by: "trashed", path: "~/gitoodo/repos/acme/app" },
      },
      { account: "a1", repo: "acme/lib", files: { by: "kept_worktrees", path: "~/dev/lib" } },
      { account: "a1", repo: "acme/web", files: { by: "nothing" } },
    ]);
    expect(s.lines.map(lineText)).toEqual([
      "acme/app removed from Gitoodo.",
      "~/gitoodo/repos/acme/app is in the trash.",
      "~/dev/lib stays: worktrees still depend on it.",
    ]);
  });

  it("a plain removal offers undo and says what stays", () => {
    const s = summarize(["acme/app"], removed, null);
    expect(s.undo).toBe("remove-1");
    expect(s.lines.map((l) => ("key" in l ? l.key : l.plural))).toEqual([
      "repoRemove.toastRemovedOne",
      "repoRemove.toastWorktreesKept",
      "repoRemove.toastDispatcher",
    ]);
  });

  it("a delete never offers undo and names refusals with a renewal", () => {
    const s = summarize(["acme/app", "acme/lib"], removed, [
      { account: "a1", repo: "acme/app", outcome: { result: "deleted", pending: true } },
      {
        account: "a2",
        repo: "acme/lib",
        outcome: { result: "missing_scope", scope: "delete_repo" },
      },
    ]);
    expect(s.undo).toBeNull();
    expect(s.renew).toEqual(["a2"]);
    const keys = s.lines.map((l) => ("key" in l ? l.key : l.plural));
    expect(keys).toContain("repoRemove.toastDeletedOne");
    expect(keys).toContain("repoRemove.toastPending");
    expect(keys).toContain("repoRemove.toastNotDeleted");
  });

  it("a failed delete says the repo left Gitoodo, so the worker line fits (#978)", () => {
    const s = summarize(["acme/app"], removed, [
      {
        account: "a1",
        repo: "acme/app",
        outcome: { result: "missing_scope", scope: "write:organization" },
      },
    ]);
    const text = s.lines.map(lineText);
    expect(text[0]).toBe(
      "acme/app removed from Gitoodo; not deleted on the forge: scope “write:organization” missing.",
    );
    expect(text).toContain("Running agents are stopped shortly.");
    expect(s.renew).toEqual(["a1"]);
  });
});

describe("promptParts (#961)", () => {
  it("splits the one-repo prompt around the name, and is null for several repos", () => {
    const parts = promptParts(["acme/api"]);
    expect(parts?.name).toBe("acme/api");
    expect(`${parts?.before ?? ""}${parts?.name ?? ""}${parts?.after ?? ""}`).toBe(
      lineText(confirmPrompt(["acme/api"])),
    );
    expect(promptParts(["a/b", "c/d"])).toBeNull();
  });
});

describe("error causes (#1088)", () => {
  it("names the cause of a failed command by its kind, never by its English message", () => {
    expect(errorText({ kind: "forge_unreachable", message: "the server is unreachable" })).toBe(
      "server unreachable",
    );
    expect(errorText({ kind: "store", message: "settings storage failed: disk full" })).toBe(
      "settings could not be saved",
    );
    expect(errorText({ kind: "brand_new", message: "raw core text" })).toBe("unknown error");
    expect(errorText("raw core text")).toBe("unknown error");
    expect(errorText(new Error("boom"))).toBe("unknown error");
  });

  it("words the forge categories of the rights check and the delete", () => {
    expect(causeText("unreachable")).toBe("server unreachable");
    expect(causeText("token_rejected")).toBe("token rejected or expired");
    expect(causeText(undefined)).toBe("unknown error");
  });

  it("a failed delete names its cause in the toast", () => {
    const s = summarize(["acme/app"], { removed: [], undo: null, local: null }, [
      { account: "a1", repo: "acme/app", outcome: { result: "failed", category: "tls" } },
    ]);
    expect(s.lines.map(lineText).join(" ")).toContain("secure connection failed (TLS)");
    expect(s.lines.map(lineText).join(" ")).not.toContain("(tls)");
  });
});

describe("undo result keeps the keyboard in the toast (#1318)", () => {
  const removed: Summary = { lines: [], undo: "u1", renew: [] };
  const undone: Summary = {
    lines: [{ key: "repoRemove.undone", vars: {} }],
    undo: null,
    renew: [],
  };

  it("updates the open toast in place, so React does not remount it", () => {
    const open = { summary: removed, id: 100 };
    const next = updateToast(open, undone, 200);
    expect(next.id).toBe(100);
    expect(next.summary).toBe(undone);
  });

  it("a toast that was already closed gets a fresh id", () => {
    expect(updateToast(null, undone, 200).id).toBe(200);
  });

  it("focus: Undo while offered, Close once the used Undo is gone, else nowhere", () => {
    expect(toastFocus(false, true)).toBe("undo");
    expect(toastFocus(true, false)).toBe("close");
    expect(toastFocus(false, false)).toBeNull();
  });
});
