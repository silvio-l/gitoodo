import { describe, expect, it } from "vitest";
import type { IntakeItem } from "./intake";
import {
  EMPTY_TRUST,
  TRUST_NOTICE_MS,
  TRUST_UNDO_MS,
  canUndo,
  createTrustStore,
  failed,
  mayTrust,
  shownNotice,
  started,
  trusted,
  undone,
  withoutTrusted,
} from "./trustAuthor";

function item(author: string, number: number): IntakeItem {
  return {
    key: `a\u0000o/r#${String(number)}\u0000intake-approval-1`,
    account: "a",
    repo: "o/r",
    number,
    kind: "issue",
    title: `Issue ${String(number)}`,
    author,
    url: "",
    blockId: "intake-approval-1",
    since: 0,
    parent: null,
  };
}

describe("trust this author (#916)", () => {
  it("is offered for people only, never for system accounts or an unknown author", () => {
    expect(mayTrust("newcomer")).toBe(true);
    for (const login of [
      "",
      "  ",
      "Ghost",
      "ghost",
      "forgejo-actions",
      "gitea-actions",
      "renovate[bot]",
      "project_12_bot",
      "group_3_bot_ab",
    ]) {
      expect(mayTrust(login), login).toBe(false);
    }
  });

  it("hides every row of a trusted author at once, in any case", () => {
    const items = [item("Newcomer", 1), item("other", 2), item("newcomer", 3)];
    const state = trusted(started(EMPTY_TRUST, "Newcomer"), "Newcomer", true, 1_000);
    expect(withoutTrusted(items, state.hidden).map((i) => i.number)).toEqual([2]);
    expect(state.busy).toBeNull();
    expect(withoutTrusted(items, EMPTY_TRUST.hidden)).toBe(items);
  });

  it("offers the undo only while its window lasts and only for a login it added", () => {
    const added = trusted(EMPTY_TRUST, "newcomer", true, 1_000);
    expect(canUndo(added, 1_000)).toBe(true);
    expect(canUndo(added, 1_000 + TRUST_UNDO_MS - 1)).toBe(true);
    expect(canUndo(added, 1_000 + TRUST_UNDO_MS)).toBe(false);
    expect(shownNotice(added, 1_000 + TRUST_UNDO_MS)).toBeNull();
    // Trusted already (listed or automatically): nothing to take back, but the rows still go.
    const already = trusted(EMPTY_TRUST, "friend", false, 1_000);
    expect(shownNotice(already, 1_000)?.outcome).toBe("already");
    expect(canUndo(already, 1_000)).toBe(false);
    expect(already.hidden).toEqual(["friend"]);
    expect(shownNotice(already, 1_000 + TRUST_NOTICE_MS)).toBeNull();
  });

  it("brings the rows back after an undo and keeps them hidden when the undo failed", () => {
    const added = trusted(EMPTY_TRUST, "newcomer", true, 1_000);
    const back = undone(started(added, "newcomer"), "newcomer", true, 2_000);
    expect(back.hidden).toEqual([]);
    expect(shownNotice(back, 2_000)?.outcome).toBe("undone");
    expect(canUndo(back, 2_000)).toBe(false);
    const stuck = undone(added, "newcomer", false, 2_000);
    expect(stuck.hidden).toEqual(["newcomer"]);
    expect(shownNotice(stuck, 2_000)?.outcome).toBe("undoFailed");
  });

  it("keeps the rows when saving failed and runs one request at a time", () => {
    const busy = started(EMPTY_TRUST, "newcomer");
    expect(started(busy, "other")).toBe(busy);
    expect(canUndo(trusted(busy, "x", true, 0), 0)).toBe(true);
    const failedState = failed(busy, "newcomer", 1_000);
    expect(failedState.hidden).toEqual([]);
    expect(failedState.busy).toBeNull();
    expect(shownNotice(failedState, 1_000)?.outcome).toBe("failed");
  });

  it("notifies on a change only", () => {
    const store = createTrustStore();
    let calls = 0;
    const stop = store.subscribe(() => {
      calls += 1;
    });
    store.change((s) => s);
    store.change((s) => started(s, "a"));
    stop();
    store.change((s) => trusted(s, "a", true, 0));
    expect(calls).toBe(1);
    expect(store.get().hidden).toEqual(["a"]);
  });
});
