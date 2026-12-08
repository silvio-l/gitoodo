import { describe, expect, it } from "vitest";
import type { SyncCause } from "../../core/errors";
import type { SnapshotEvent } from "../../core/types";
import {
  repoLoadProblem,
  accountHealth,
  addWaitingView,
  canRemoveWaitingView,
  hasDefaultName,
  moveWaitingView,
  newViewId,
  removeWaitingView,
  renameWaitingView,
  clampInterval,
  enabledRepoCount,
  intervalChoices,
  intervalText,
  keychainKey,
  notificationsSummary,
  parseLabels,
  repoEnabled,
  setNotification,
  setRepoEnabled,
  canDropAccount,
  setViewAccount,
  setViewFlag,
  setViewKind,
  setViewLabels,
  setViewRepo,
  setViewRepoMode,
  toCmdError,
  viewCoversAccount,
  viewHasRepo,
  waitingViews,
  wizardErrorKey,
  wizardErrorText,
} from "./model";

function snapshot(cause: SyncCause | null, synced = true): SnapshotEvent {
  return {
    account: "acc-1",
    questions: [],
    dashboard: [],
    error: cause === null ? null : "English text the UI never reads",
    cause,
    repos: null,
    synced,
  };
}

describe("account health", () => {
  it("is pending until the first poll finished", () => {
    expect(accountHealth(undefined).state).toBe("pending");
    expect(accountHealth(snapshot(null, false)).state).toBe("pending");
    expect(accountHealth(snapshot(null)).state).toBe("connected");
  });

  it("marks rejected tokens and missing scopes as invalid", () => {
    expect(accountHealth(snapshot({ code: "token_rejected" })).state).toBe("invalid");
    expect(accountHealth(snapshot({ code: "missing_scope", scope: "read:issue" })).state).toBe(
      "invalid",
    );
  });

  it("keeps other failures apart from an invalid token", () => {
    expect(accountHealth(snapshot({ code: "unreachable" })).state).toBe("failing");
    expect(accountHealth(snapshot({ code: "tls" })).state).toBe("failing");
  });
});

describe("value labels", () => {
  it("shows seconds below two minutes and minutes above", () => {
    expect(intervalText(30)).toEqual({ key: "settings.everySeconds", count: 30 });
    expect(intervalText(60)).toEqual({ key: "settings.everySeconds", count: 60 });
    expect(intervalText(300)).toEqual({ key: "settings.everyMinutes", count: 5 });
    expect(intervalText(150)).toEqual({ key: "settings.everySeconds", count: 150 });
  });

  it("names the Windows credential store only on Windows", () => {
    expect(keychainKey("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe(
      "settings.keychainWindows",
    );
    expect(keychainKey("Mozilla/5.0 (Macintosh; Intel Mac OS X 15_0)")).toBe(
      "settings.keychainMac",
    );
  });
});

describe("wizard errors", () => {
  it("keeps only kind and scope of a command error, never the message", () => {
    expect(
      toCmdError({ kind: "token_forbidden", message: "secret detail", missing_scope: "api" }),
    ).toEqual({ kind: "token_forbidden", message: "", missing_scope: "api" });
    expect(toCmdError(new Error("boom"))).toEqual({ kind: "failed", message: "" });
  });

  it("keeps the wait of a rate limit and names it in seconds or whole minutes (#337)", () => {
    expect(toCmdError({ kind: "rate_limited", message: "x", retry_after_secs: 45 })).toEqual({
      kind: "rate_limited",
      message: "",
      retry_after_secs: 45,
    });
    expect(wizardErrorText("rate_limited", 45)).toEqual({
      plural: "settings.errRateLimitedSeconds",
      count: 45,
    });
    expect(wizardErrorText("rate_limited", 121)).toEqual({
      plural: "settings.errRateLimitedMinutes",
      count: 3,
    });
    expect(wizardErrorText("rate_limited", null)).toEqual({ key: "settings.errRateLimited" });
    expect(wizardErrorText("rate_limited", 0)).toEqual({ key: "settings.errRateLimited" });
    expect(wizardErrorText("token_rejected", 30)).toEqual({ key: "settings.errTokenRejected" });
  });

  it("translates known kinds and falls back for unknown ones", () => {
    expect(wizardErrorKey("token_rejected")).toBe("settings.errTokenRejected");
    expect(wizardErrorKey("store")).toBe("settings.errFailed");
  });

  it("gives not found, server error, unexpected response and rate limit their own text", () => {
    const keys = ["not_found", "server_error", "unexpected_response", "rate_limited"].map(
      wizardErrorKey,
    );
    expect(new Set(keys).size).toBe(4);
    expect(keys).not.toContain("settings.errFailed");
  });
});

describe("interval bounds", () => {
  it("clamps to 30 s .. 15 min and rounds to whole seconds", () => {
    expect(clampInterval(29)).toBe(30);
    expect(clampInterval(30)).toBe(30);
    expect(clampInterval(900)).toBe(900);
    expect(clampInterval(901)).toBe(900);
    expect(clampInterval(90.6)).toBe(91);
  });

  it("falls back to the default for unreadable values", () => {
    expect(clampInterval(Number.NaN)).toBe(60);
    expect(clampInterval(Number.POSITIVE_INFINITY)).toBe(60);
  });

  it("offers the fixed steps plus a stored value in between, all within bounds", () => {
    expect(intervalChoices(60)).toEqual([30, 60, 120, 300, 600, 900]);
    expect(intervalChoices(90)).toEqual([30, 60, 90, 120, 300, 600, 900]);
    expect(intervalChoices(5)).toEqual([30, 60, 120, 300, 600, 900]);
    expect(intervalChoices(3600)).toEqual([30, 60, 120, 300, 600, 900]);
  });
});

describe("repo switches", () => {
  const off = [{ account_id: "a", full_name: "o/x" }];

  it("treats repos as on unless listed for the same account", () => {
    expect(repoEnabled(off, "a", "o/x")).toBe(false);
    expect(repoEnabled(off, "b", "o/x")).toBe(true);
    expect(repoEnabled(off, "a", "o/y")).toBe(true);
  });

  it("adds and removes entries without duplicates", () => {
    expect(setRepoEnabled(off, "a", "o/y", false)).toEqual([
      ...off,
      { account_id: "a", full_name: "o/y" },
    ]);
    expect(setRepoEnabled(off, "a", "o/x", false)).toEqual(off);
    expect(setRepoEnabled(off, "a", "o/x", true)).toEqual([]);
  });

  it("counts the switched-on repos of one account", () => {
    expect(enabledRepoCount(off, "a", ["o/x", "o/y", "o/z"])).toBe(2);
    expect(enabledRepoCount(off, "b", ["o/x"])).toBe(1);
  });
});

describe("notifications", () => {
  it("summarizes the switched-on kinds", () => {
    expect(notificationsSummary(["question"], true)).toBe("settings.notifyQuestionsReminder");
    expect(notificationsSummary(["question"], false)).toBe("settings.notifyQuestions");
    expect(notificationsSummary([], true)).toBe("settings.notifyReminderOnly");
    expect(notificationsSummary([], false)).toBe("settings.off");
  });

  it("switches one kind and keeps a stable order", () => {
    expect(setNotification("question", true)).toEqual(["question"]);
    expect(setNotification("question", false)).toEqual([]);
  });
});

describe("view switches", () => {
  const views: unknown[] = [
    { type: "waiting_for_me", id: "waiting-for-me", name: "Waiting for me", repos: ["o/x"] },
    { type: "label_dashboard", id: "board", name: "Board" },
    {
      type: "waiting_for_me",
      id: "mine",
      name: "Mine",
      counts_in_tray: true,
      hide_if_my_comment_last: false,
    },
  ];

  it("reads waiting views with the core defaults", () => {
    expect(waitingViews(views)).toEqual([
      {
        id: "waiting-for-me",
        name: "Waiting for me",
        counts_in_tray: false,
        hide_if_my_comment_last: true,
        assigned_to_me: false,
        labels_include: [],
        labels_exclude: [],
        kind: null,
        accounts: [],
        repos: { mode: "all" },
      },
      {
        id: "mine",
        name: "Mine",
        counts_in_tray: true,
        hide_if_my_comment_last: false,
        assigned_to_me: false,
        labels_include: [],
        labels_exclude: [],
        kind: null,
        accounts: [],
        repos: { mode: "all" },
      },
    ]);
  });

  it("changes one flag and passes every other field through", () => {
    const next = setViewFlag(views, "waiting-for-me", "counts_in_tray", true);
    expect(next[0]).toEqual({ ...(views[0] as object), counts_in_tray: true });
    expect(next[1]).toBe(views[1]);
    expect(next[2]).toBe(views[2]);
  });

  it("reads the stored criteria of a view (#143)", () => {
    const stored = [
      {
        type: "waiting_for_me",
        id: "v",
        name: "V",
        assigned_to_me: true,
        labels_include: ["an:mensch", 3],
        labels_exclude: "wontfix",
      },
    ];
    expect(waitingViews(stored)[0]).toMatchObject({
      assigned_to_me: true,
      labels_include: ["an:mensch"],
      labels_exclude: [],
    });
  });

  it("parses typed labels and replaces one list only (#143)", () => {
    expect(parseLabels(" an:mensch, ,prio,AN:Mensch ,")).toEqual(["an:mensch", "prio"]);
    expect(parseLabels("")).toEqual([]);
    const next = setViewLabels(views, "mine", "labels_exclude", ["wontfix"]);
    expect(next[2]).toEqual({ ...(views[2] as object), labels_exclude: ["wontfix"] });
    expect(next[0]).toBe(views[0]);
    expect(next[1]).toBe(views[1]);
  });
});

describe("named views (#145)", () => {
  const board = { type: "agent_dashboard", id: "board", name: "Board" };
  const first = { type: "waiting_for_me", id: "waiting-for-me", name: "Waiting for me" };
  const second = { type: "waiting_for_me", id: "view-1", name: "Reviews", counts_in_tray: false };
  const views: unknown[] = [first, board, second];
  const ids = (list: readonly unknown[]) => list.map((v) => (v as { id: string }).id);

  it("creates a counting view with a free id and no criteria", () => {
    const next = addWaitingView(views, "  Urgent ");
    expect(next.slice(0, 3)).toEqual(views);
    expect(next[3]).toMatchObject({
      type: "waiting_for_me",
      id: "view-2",
      name: "Urgent",
      counts_in_tray: true,
      assigned_to_me: false,
      labels_include: [],
      labels_exclude: [],
      hide_if_my_comment_last: true,
    });
    expect(newViewId([])).toBe("view-1");
  });

  it("renames one view and ignores a blank name", () => {
    expect(renameWaitingView(views, "view-1", " Code ")[2]).toEqual({ ...second, name: "Code" });
    expect(renameWaitingView(views, "view-1", "   ")).toBe(views);
    expect(renameWaitingView(views, "board", "X")[1]).toBe(board);
  });

  it("reorders among the waiting views and leaves other types in place", () => {
    expect(ids(moveWaitingView(views, "view-1", -1))).toEqual([
      "view-1",
      "board",
      "waiting-for-me",
    ]);
    expect(ids(moveWaitingView(views, "waiting-for-me", 1))).toEqual([
      "view-1",
      "board",
      "waiting-for-me",
    ]);
    expect(moveWaitingView(views, "waiting-for-me", -1)).toBe(views);
    expect(moveWaitingView(views, "view-1", 1)).toBe(views);
    expect(moveWaitingView(views, "nope", 1)).toBe(views);
  });

  it("deletes a view but always keeps one", () => {
    const fewer = removeWaitingView(views, "waiting-for-me");
    expect(ids(fewer)).toEqual(["board", "view-1"]);
    expect(canRemoveWaitingView(fewer)).toBe(false);
    expect(removeWaitingView(fewer, "view-1")).toBe(fewer);
  });

  it("translates only the untouched default name", () => {
    expect(hasDefaultName(first)).toBe(true);
    expect(hasDefaultName({ ...first, name: "Mine" })).toBe(false);
    expect(hasDefaultName({ id: "view-1", name: "Waiting for me" })).toBe(false);
  });
});

describe("kind, account and repo criteria (#146)", () => {
  // Shape the #145 editor stored: none of the new criteria.
  const legacy = {
    type: "waiting_for_me",
    id: "view-1",
    name: "Mine",
    repos: { mode: "all" },
    labels_include: ["an:mensch"],
    labels_exclude: ["wontfix"],
    assigned_to_me: true,
    hide_if_my_comment_last: true,
    counts_in_tray: true,
  };
  const board = { type: "agent_dashboard", id: "board", name: "Board" };
  const views: unknown[] = [legacy, board];
  const known = ["a", "b", "c"];
  const view = (list: readonly unknown[]) => {
    const found = waitingViews(list).find((v) => v.id === "view-1");
    if (found === undefined) throw new Error("view-1 missing");
    return found;
  };
  const repo = (account_id: string, full_name: string) => ({ account_id, full_name });

  it("reads views stored without the new criteria as unrestricted", () => {
    const v = view(views);
    expect(v).toMatchObject({ kind: null, accounts: [], repos: { mode: "all" } });
    expect(known.every((id) => viewCoversAccount(v, id))).toBe(true);
    expect(viewHasRepo(v, repo("a", "o/x"))).toBe(true);
    expect(addWaitingView([], "New")[0]).toMatchObject({
      kind: null,
      accounts: [],
      repos: { mode: "all" },
    });
  });

  it("drops unreadable stored values instead of restricting", () => {
    const odd = [
      {
        ...legacy,
        kind: "merge_request",
        accounts: ["a", 7],
        repos: { mode: "selection", repos: [repo("a", "o/x"), { full_name: "o/y" }, "o/z"] },
      },
    ];
    expect(view(odd)).toMatchObject({
      kind: null,
      accounts: ["a"],
      repos: { mode: "selection", repos: [repo("a", "o/x")] },
    });
    expect(view([{ ...legacy, repos: ["o/x"] }]).repos).toEqual({ mode: "all" });
  });

  it("sets the kind and keeps the other criteria", () => {
    const pulls = setViewKind(views, "view-1", "pull");
    expect(pulls[0]).toEqual({ ...legacy, kind: "pull" });
    expect(pulls[1]).toBe(board);
    expect(view(setViewKind(pulls, "view-1", null)).kind).toBeNull();
  });

  it("switches accounts against the known ones and keeps the last one", () => {
    const withoutB = setViewAccount(views, "view-1", "b", false, known);
    expect(view(withoutB).accounts).toEqual(["a", "c"]);
    const onlyA = setViewAccount(withoutB, "view-1", "c", false, known);
    expect(view(onlyA).accounts).toEqual(["a"]);
    expect(canDropAccount(view(onlyA), "a", known)).toBe(false);
    expect(setViewAccount(onlyA, "view-1", "a", false, known)).toBe(onlyA);
    // Switching all back on stores "all", so later accounts are covered too.
    const all = setViewAccount(
      setViewAccount(onlyA, "view-1", "b", true, known),
      "view-1",
      "c",
      true,
      known,
    );
    expect(view(all).accounts).toEqual([]);
    // Ids of removed accounts are not kept.
    const stale = [{ ...legacy, accounts: ["gone", "a"] }];
    expect(view(setViewAccount(stale, "view-1", "b", true, known)).accounts).toEqual(["a", "b"]);
    expect(setViewAccount(views, "nope", "a", false, known)).toBe(views);
  });

  it("switches the repo scope and picks repos per account", () => {
    const selection = setViewRepoMode(views, "view-1", "selection");
    expect(view(selection).repos).toEqual({ mode: "selection", repos: [] });
    expect(viewHasRepo(view(selection), repo("a", "o/x"))).toBe(false);
    expect(setViewRepoMode(selection, "view-1", "selection")).toBe(selection);
    const picked = setViewRepo(selection, "view-1", repo("a", "o/x"), true);
    expect(view(picked).repos).toEqual({ mode: "selection", repos: [repo("a", "o/x")] });
    // Same name, other account: a different repo.
    expect(viewHasRepo(view(picked), repo("b", "o/x"))).toBe(false);
    expect(setViewRepo(picked, "view-1", repo("a", "o/x"), true)).toBe(picked);
    expect(view(setViewRepo(picked, "view-1", repo("a", "o/x"), false)).repos).toEqual({
      mode: "selection",
      repos: [],
    });
    // Picking does nothing while the view covers all repos.
    expect(setViewRepo(views, "view-1", repo("a", "o/x"), true)).toBe(views);
    expect(view(setViewRepoMode(picked, "view-1", "all")).repos).toEqual({ mode: "all" });
  });

  it("combines the new criteria with the existing ones", () => {
    let next: readonly unknown[] = setViewKind(views, "view-1", "issue");
    next = setViewAccount(next, "view-1", "c", false, known);
    next = setViewRepoMode(next, "view-1", "selection");
    next = setViewRepo(next, "view-1", repo("b", "o/y"), true);
    next = setViewFlag(next, "view-1", "hide_if_my_comment_last", false);
    next = setViewLabels(next, "view-1", "labels_include", ["prio"]);
    expect(view(next)).toMatchObject({
      kind: "issue",
      accounts: ["a", "b"],
      repos: { mode: "selection", repos: [repo("b", "o/y")] },
      assigned_to_me: true,
      labels_include: ["prio"],
      labels_exclude: ["wontfix"],
      hide_if_my_comment_last: false,
      counts_in_tray: true,
    });
    expect(next[1]).toBe(board);
  });
});

describe("repoLoadProblem", () => {
  it("offers the keychain approval instead of a generic failure", () => {
    const keychain = (reason: string) =>
      repoLoadProblem({ kind: "keychain", reason, message: "English text the UI never reads" });
    expect(keychain("access_needed")).toEqual({ kind: "keychain", cause: "keychain_access" });
    expect(keychain("denied")).toEqual({ kind: "keychain", cause: "keychain_denied" });
  });

  it("reads the command error object the repo list rejects with", () => {
    // The English message is never matched (#1088): only the kind and its reason count.
    expect(
      repoLoadProblem({
        kind: "forge_failure",
        message: "the forge request failed: keychain access needs approval",
      }),
    ).toEqual({ kind: "cause", key: "shell.causeFailed", vars: {} });
    expect(
      repoLoadProblem({ kind: "forge_unreachable", message: "the server is unreachable" }),
    ).toEqual({
      kind: "cause",
      key: "shell.causeUnreachable",
      vars: {},
    });
    expect(
      repoLoadProblem({ kind: "token_forbidden", message: "x", missing_scope: "read:repository" }),
    ).toEqual({
      kind: "cause",
      key: "shell.causeMissingScope",
      vars: { scope: "read:repository" },
    });
    expect(repoLoadProblem({ kind: "token_rejected", message: "x" })).toEqual({
      kind: "cause",
      key: "shell.causeTokenRejected",
      vars: {},
    });
  });

  it("names other causes without the raw text", () => {
    expect(repoLoadProblem("the server is unreachable: 10.0.0.1")).toEqual({
      kind: "cause",
      key: "shell.causeFailed",
      vars: {},
    });
    expect(repoLoadProblem(new Error("boom"))).toEqual({
      kind: "cause",
      key: "shell.causeFailed",
      vars: {},
    });
  });
});
