import { describe, expect, it } from "vitest";
import type { NotifyTarget } from "../core/api";
import { openNotificationTarget, type TargetNavigation } from "./notificationTarget";
import { INITIAL, reduce, type RouterState } from "./router";

/** Runs `target` through the real router, starting from `from`; `status` tells if it opened. */
function click(target: NotifyTarget, from: RouterState = INITIAL) {
  let state = from;
  let status = false;
  const nav: TargetNavigation = {
    showTab: (tab) => {
      state = reduce(state, { type: "tab", tab });
    },
    openDetail: (item) => {
      state = reduce(state, { type: "detail", item });
    },
    openRepo: (key, item) => {
      state = reduce(
        state,
        item === undefined
          ? { type: "repo", key }
          : { type: "repo", key, focus: { kind: "item", number: item } },
      );
    },
    openHosts: () => {
      state = reduce(state, { type: "settings", account: null, page: "hosts" });
    },
    openStatus: () => {
      status = true;
    },
    openStorage: () => {
      state = reduce(state, { type: "settings", account: null, page: "storage" });
    },
    openPermissions: () => {
      state = reduce(state, { type: "settings", account: null, page: "permissions" });
    },
  };
  openNotificationTarget(target, nav);
  return { state, status };
}

const ON_SETTINGS = reduce(reduce(INITIAL, { type: "repos" }), {
  type: "settings",
  account: null,
  page: "about",
});

describe("a click on a notification (#939)", () => {
  it("opens the question's card over Fragen an mich, wherever the window was", () => {
    const { state } = click(
      { kind: "question", account: "fj", repo: "me/app", number: 7 },
      ON_SETTINGS,
    );
    expect(state.view).toBe("detail");
    expect(state.selected).toEqual({ account: "fj", repo: "me/app", number: 7 });
    // Back leads to the list, not to the settings it covered.
    expect(state.tab).toBe("questions");
    expect(reduce(state, { type: "back" }).view).toBe("questions");
  });

  it("opens an issue or pull request on its repository's page", () => {
    const { state } = click({ kind: "item", account: "fj", repo: "me/app", number: 12 });
    expect(state.view).toBe("repo");
    expect(state.repo).toBe("fj/me/app");
    expect(state.repoFocus).toEqual({ kind: "item", number: 12 });
    // The page opened it: returning to the page later does not open it again.
    const taken = reduce(state, { type: "repoFocusTaken" });
    expect(taken.repoFocus).toBeNull();
    expect(reduce(taken, { type: "repoFocusTaken" })).toBe(taken);
  });

  it("opens a repository without an item as before", () => {
    const opened = click({ kind: "item", account: "fj", repo: "me/app", number: 3 }).state;
    expect(reduce(opened, { type: "repo", key: "fj/me/other" }).repoFocus).toBeNull();
  });

  it("opens Fragen an mich for several new questions", () => {
    const { state } = click({ kind: "questions" }, ON_SETTINGS);
    expect(state.view).toBe("questions");
    expect(state.trail).toEqual([]);
  });

  it("opens the worker machines in the settings for a host wait", () => {
    const { state } = click({ kind: "hosts" });
    expect(state.view).toBe("settings");
    expect(state.settingsPage).toBe("hosts");
  });

  it("opens the status page for an invalid configuration", () => {
    const { state, status } = click({ kind: "status" });
    expect(status).toBe(true);
    expect(state).toBe(INITIAL);
  });

  it("opens Settings › Storage for a disk warning (#970)", () => {
    const { state } = click({ kind: "storage" }, ON_SETTINGS);
    expect(state.view).toBe("settings");
    expect(state.settingsPage).toBe("storage");
  });

  it("opens the permissions page for the Full Disk Access hint", () => {
    const { state } = click({ kind: "permissions" }, ON_SETTINGS);
    expect(state.settingsPage).toBe("permissions");
  });
});
