// #1499: the date of a release node, its overdue state and the edits that show before the forge
// answers.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { beforeAll, describe, expect, it } from "vitest";

import type { ReleaseEdited, ReleaseEditView } from "../../core/api";
import type { PlannedRelease, ReleaseReport } from "../../core/types";
import { setLanguage } from "../../i18n";
import { releaseHandlers } from "../../platform/demo/release";
import type { ReleaseRepoView } from "./release";
import { chipParts, dueState, isoDay, overlayKey, withOverlays } from "./releaseChip";
import { editRequest, editWarningText } from "./ReleaseEditDialog";
import { PENDING_MS } from "./releaseEdit";

const NOW = new Date(2026, 10, 20, 10, 0);

beforeAll(() => {
  setLanguage("en");
});

describe("the due date", () => {
  it("is due on its day and overdue from the next one", () => {
    expect(dueState("2026-11-20", NOW).kind).toBe("due");
    expect(dueState("2026-11-19", NOW).kind).toBe("overdue");
    expect(dueState(null, NOW).kind).toBe("none");
    expect(dueState("not a date", NOW).kind).toBe("none");
  });

  it("is said shortly, with the year only when it differs", () => {
    expect(chipParts("2026-12-01", null, NOW)).toEqual(["due 1 Dec"]);
    expect(chipParts("2026-11-11", 12, NOW)).toEqual(["overdue since 11 Nov", "12 open"]);
    expect(chipParts("2027-01-05", null, NOW)).toEqual(["due 5 Jan 2027"]);
    expect(chipParts(undefined, null, NOW)).toEqual([]);
  });

  it("suggests a week later when moving the date", () => {
    expect(isoDay(NOW, 7)).toBe("2026-11-27");
    expect(isoDay(new Date(2026, 11, 28), 7)).toBe("2027-01-04");
  });
});

describe("edits before the forge answers", () => {
  const release = (r: Partial<PlannedRelease>): PlannedRelease => ({
    id: 1,
    title: "v1.4.0",
    due: "2026-12-01",
    next: true,
    items: [],
    ...r,
  });
  const repo: ReleaseRepoView = {
    key: "a/o/r",
    accountId: "a",
    fullName: "o/r",
    items: [],
    progress: {
      done: 0,
      total: 0,
      percent: 0,
      counts: { open: 0, "in-progress": 0, merged: 0, closed: 0 },
    },
    releases: [release({}), { id: 2, title: "v1.5.0", next: false, items: [] }],
  };

  it("takes a reopened release out of the closed ones at once (#1419)", () => {
    const closed = {
      ...repo,
      closed: [
        { id: 7, title: "v1.3.0" },
        { id: 6, title: "v1.2.0" },
      ],
    };
    const restore: PlannedRelease = { id: 7, title: "v1.3.0", items: [] };
    const [shown] = withOverlays(
      [closed],
      new Map([[overlayKey(repo.key, 7), { restore, saved: 100 }]]),
      200,
    );
    expect(shown?.closed?.map((c) => c.id)).toEqual([6]);
    expect(shown?.releases?.map((r) => r.title)).toEqual(["v1.4.0", "v1.5.0", "v1.3.0"]);
    // Other edits keep the closed releases.
    const [kept] = withOverlays(
      [closed],
      new Map([[overlayKey(repo.key, 1), { title: "v1.4.1" }]]),
      0,
    );
    expect(kept?.closed).toEqual(closed.closed);
  });

  it("shows a new version and date at once", () => {
    const [shown] = withOverlays(
      [repo],
      new Map([[overlayKey(repo.key, 1), { title: "v1.4.1", due: "2026-12-24" }]]),
      0,
    );
    expect(shown?.releases?.[0]).toMatchObject({ id: 1, title: "v1.4.1", due: "2026-12-24" });
    expect(shown?.releases?.[1]).toBe(repo.releases?.[1]);
  });

  it("drops a removed date and hides a closed release", () => {
    const [shown] = withOverlays(
      [repo],
      new Map([
        [overlayKey(repo.key, 1), { due: null }],
        [overlayKey(repo.key, 2), { closed: true }],
      ]),
      0,
    );
    expect(shown?.releases).toHaveLength(1);
    expect(shown?.releases?.[0]?.due).toBeUndefined();
  });

  it("holds while the report lags behind and gives way after a while (#1512)", () => {
    const overlays = new Map([[overlayKey(repo.key, 1), { title: "v1.4.1", saved: 100 }]]);
    // A report read right after the save may still be stale: the edit stays.
    expect(withOverlays([repo], overlays, 200)[0]?.releases?.[0]?.title).toBe("v1.4.1");
    expect(withOverlays([repo], overlays, 100 + PENDING_MS + 1)[0]).toBe(repo);
  });
});

describe("the edit sheet", () => {
  const view: ReleaseEditView = {
    id: 7,
    title: "v1.4.0",
    due: "2026-12-01",
    description: "",
    open: true,
    group: false,
    can_clear_due: true,
    taken: ["v1.5.0"],
    run: null,
  };

  it("sends only what changed", () => {
    expect(
      editRequest(view, { title: "v1.4.0", due: "2026-12-01", description: "" }, "edit_dialog"),
    ).toBeNull();
    expect(
      editRequest(view, { title: " v1.4.1 ", due: "2026-12-01", description: "" }, "edit_dialog"),
    ).toEqual({ milestone: 7, title: "v1.4.1", due: { kind: "keep" }, trigger: "edit_dialog" });
    expect(
      editRequest(view, { title: "v1.4.0", due: "", description: "" }, "edit_dialog")?.due,
    ).toEqual({ kind: "clear" });
    expect(
      editRequest(view, { title: "v1.4.0", due: "2026-12-08", description: "x" }, "move_date"),
    ).toEqual({
      milestone: 7,
      due: { kind: "set", date: "2026-12-08" },
      description: "x",
      trigger: "move_date",
    });
  });

  it("names what a save would change for the autopilot", () => {
    expect(
      editWarningText({ warning: "next_changes", before: "v1.4.0", after: "v1.5.0", tie: false }),
    ).toBe(
      "Afterwards v1.5.0 is the next release instead of v1.4.0; the autopilot then works on it.",
    );
    expect(
      editWarningText({ warning: "next_changes", before: "v1.4.0", after: null, tie: true }),
    ).toContain("level");
    expect(editWarningText({ warning: "off_scheme", scheme: "semver" })).toContain(
      "version scheme",
    );
    expect(editWarningText({ warning: "tag_exists", tag: "v1.6.0", commit: "0123456" })).toBe(
      "Tag v1.6.0 exists already (on 0123456). Completing the release then uses it, moves it or takes another version.",
    );
  });
});

describe("editing in the browser demo", { timeout: 20_000 }, () => {
  const call = (name: string, args: Record<string, unknown> = {}): unknown => {
    const handler = releaseHandlers[name];
    if (handler === undefined) throw new Error(name);
    return handler(args);
  };
  const first = () => {
    const repo = (call("release_status") as ReleaseReport).repos[0];
    if (repo === undefined) throw new Error("no repo");
    return repo;
  };
  const args = () => ({ account: first().account_id, repo: first().full_name });

  it("reads a release with the other versions", () => {
    const view = call("release_edit_view", { ...args(), milestone: 1 }) as ReleaseEditView;
    expect(view.title).toBe("v1.4.0");
    // The closed releases of the demo are taken too (#1419).
    expect(view.taken).toEqual(["v1.5.0", "v1.3.0", "v1.2.0"]);
    expect(call("release_edit_view", { ...args(), milestone: 999 })).toBeNull();
  });

  it("refuses a version that is taken", () => {
    const edited = call("release_edit", {
      ...args(),
      request: { milestone: 1, title: "V1.5.0", trigger: "edit_dialog" },
    }) as ReleaseEdited;
    expect(edited).toEqual({ outcome: "refused", refusal: { reason: "taken", title: "v1.5.0" } });
  });

  it("moves the date, closes and reopens", () => {
    const moved = call("release_edit", {
      ...args(),
      request: { milestone: 1, due: { kind: "set", date: "2026-12-24" }, trigger: "move_date" },
    }) as ReleaseEdited;
    expect(moved).toMatchObject({ outcome: "done", due: "2026-12-24", open: true });
    expect(first().release.releases?.find((r) => r.id === 1)?.due).toBe("2026-12-24");
    call("release_edit", {
      ...args(),
      request: { milestone: 2, open: false, trigger: "edit_dialog" },
    });
    expect(first().release.releases?.map((r) => r.title)).toEqual(["v1.4.0"]);
    call("release_edit", { ...args(), request: { milestone: 2, open: true, trigger: "reopen" } });
    expect(first().release.releases?.map((r) => r.title)).toEqual(["v1.4.0", "v1.5.0"]);
  });

  it("lists the closed releases and reopens one after asking (#1419)", () => {
    expect(first().release.closed?.map((c) => c.title)).toEqual(["v1.3.0", "v1.2.0"]);
    const reopen = { milestone: 91, open: true, trigger: "reopen_closed" };
    const asked = call("release_edit", { ...args(), request: reopen }) as ReleaseEdited;
    expect(asked).toMatchObject({ outcome: "confirm" });
    expect(first().release.closed?.map((c) => c.title)).toEqual(["v1.3.0", "v1.2.0"]);
    const done = call("release_edit", {
      ...args(),
      request: { ...reopen, confirmed: true },
    }) as ReleaseEdited;
    expect(done).toMatchObject({ outcome: "done", open: true, next: "v1.3.0" });
    expect(first().release.closed?.map((c) => c.title)).toEqual(["v1.2.0"]);
    expect(first().release.releases?.[0]?.title).toBe("v1.3.0");
    // Back as it was, for the tests after it.
    call("release_edit", {
      ...args(),
      request: { milestone: 91, open: false, trigger: "edit_dialog" },
    });
  });
});

describe("edits only from their sheet", () => {
  it("calls the edit command from the sheet's save and the reopen action only", () => {
    const root = fileURLToPath(new URL("../..", import.meta.url));
    const read = (file: string) => readFileSync(`${root}${file}`, "utf8");
    expect(read("views/dashboard/ReleaseEditDialog.tsx").match(/editRelease\(/g)).toHaveLength(1);
    expect(read("views/dashboard/ReleaseView.tsx")).toMatch(
      /editRelease\(repo\.accountId[^]*trigger: "reopen"/,
    );
  });
});
