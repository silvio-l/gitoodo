// #1512: a removal shows at once on its row, names its steps after a moment, takes the release
// out of the view once the forge confirmed it and comes back as it was when it fails. The
// autopilot's choice shows at once in the row and the menu alike and holds until the report has it.
import { beforeAll, describe, expect, it } from "vitest";

import type { ReleaseRemoval, ReleaseRemoveRequest } from "../../core/api";
import type { PlannedRelease, ReleaseItem, ReleaseReport } from "../../core/types";
import { setLanguage } from "../../i18n";
import { demoRemoveRelease, releaseHandlers } from "../../platform/demo/release";
import type { ReleaseRepoView } from "./release";
import { focusFor, overlayKey, withFocus, withOverlays, type FocusOverlay } from "./releaseChip";
import { PENDING_MS } from "./releaseEdit";
import { focusShort, focusValue } from "./releaseFocus";
import { removalNote } from "./ReleaseRemoveDialog";
import {
  endWork,
  removalFailedText,
  removedOverlay,
  reopenedOverlay,
  startWork,
  STEPS_AFTER_MS,
  stepWork,
  workText,
} from "./releaseWork";

beforeAll(() => {
  setLanguage("en");
});

const item = (number: number, state: ReleaseItem["state"] = "open"): ReleaseItem => ({
  number,
  title: `Issue ${String(number)}`,
  html_url: "",
  state,
  reason: "milestone",
});

const v100: PlannedRelease = {
  id: 1,
  title: "v1.0.0",
  next: true,
  items: [item(1), item(2), item(3, "closed")],
};
const v110: PlannedRelease = { id: 2, title: "v1.1.0", next: false, items: [item(4)] };
const v120: PlannedRelease = { id: 3, title: "v1.2.0", next: false, items: [] };

const repo: ReleaseRepoView = {
  key: "a/o/r",
  accountId: "a",
  fullName: "o/r",
  items: v100.items,
  progress: {
    done: 1,
    total: 3,
    percent: 33,
    counts: { open: 2, "in-progress": 0, merged: 0, closed: 1 },
  },
  releases: [v100, v110, v120],
};

const done = (
  moved: number[],
  to: string | null,
): Extract<ReleaseRemoval, { outcome: "done" }> => ({
  outcome: "done",
  title: "v1.0.0",
  mode: "delete",
  moved,
  moved_to: to,
  unlinked: [],
  tag_deleted: null,
  tag_failed: null,
});

const request = (open_to: ReleaseRemoveRequest["open_to"]): ReleaseRemoveRequest => ({
  milestone: 1,
  mode: "delete",
  open_to,
  unlink_closed: false,
  delete_tag: false,
});

describe("the row while a removal runs", () => {
  it("says at once that it runs and names the steps after a moment", () => {
    let work = startWork(new Map(), "k", "remove", 1_000);
    const shown = () => {
      const w = work.get("k");
      if (w === undefined) throw new Error("no work");
      return w;
    };
    expect(workText(shown(), 1_000)).toBe("Removing …");
    work = stepWork(work, "k", { step: "move", done: 3, total: 4 });
    expect(workText(shown(), 1_000 + STEPS_AFTER_MS - 1)).toBe("Removing …");
    expect(workText(shown(), 1_000 + STEPS_AFTER_MS)).toBe(
      "Moving issues 3 of 4 · Deleting the release",
    );
    work = stepWork(work, "k", { step: "milestone" });
    expect(workText(shown(), 9_000)).toBe("Deleting the release …");
    work = stepWork(work, "k", { step: "tag" });
    expect(workText(shown(), 9_000)).toBe("Deleting the tag …");
    expect(endWork(work, "k").size).toBe(0);
  });

  it("says closing for a close", () => {
    const work = {
      kind: "close" as const,
      started: 0,
      progress: { step: "unlink" as const, done: 1, total: 2 },
    };
    expect(workText(work, 0)).toBe("Closing …");
    expect(workText(work, STEPS_AFTER_MS)).toBe("Unlinking issues 1 of 2 · Closing the release");
  });

  it("ignores a step of a removal that already ended", () => {
    const none = new Map();
    expect(stepWork(none, "k", { step: "milestone" })).toBe(none);
  });
});

describe("a confirmed removal", () => {
  const key = overlayKey(repo.key, 1);

  it("takes the release out at once and its open issues to the next one", () => {
    const overlay = removedOverlay(done([1, 2], "v1.1.0"), request({ kind: "next" }), 100);
    const [shown] = withOverlays([repo], new Map([[key, overlay]]), 100);
    expect(shown?.releases?.map((r) => r.title)).toEqual(["v1.1.0", "v1.2.0"]);
    expect(shown?.releases?.[0]?.next).toBe(true);
    expect(shown?.items.map((i) => i.number)).toEqual([4, 1, 2]);
    expect(shown?.progress.total).toBe(3);
  });

  it("takes them to a chosen later release", () => {
    const overlay = removedOverlay(
      done([1, 2], "v1.2.0"),
      request({ kind: "release", id: 3 }),
      100,
    );
    const [shown] = withOverlays([repo], new Map([[key, overlay]]), 100);
    expect(shown?.releases?.find((r) => r.id === 3)?.items.map((i) => i.number)).toEqual([1, 2]);
    expect(shown?.items.map((i) => i.number)).toEqual([4]);
  });

  it("holds while the report is stale and gives way after a while", () => {
    const overlay = removedOverlay(done([1, 2], null), request({ kind: "none" }), 100);
    const all = new Map([[key, overlay]]);
    expect(withOverlays([repo], all, 100 + PENDING_MS)[0]?.releases).toHaveLength(2);
    expect(withOverlays([repo], all, 101 + PENDING_MS)[0]).toBe(repo);
  });

  it("says what went where", () => {
    expect(removalNote(done([1, 2, 5, 6], "v0.1.0"))).toBe(
      "v1.0.0 removed · 4 issues moved to v0.1.0.",
    );
    expect(removalNote(done([1], null), true)).toBe(
      "v1.0.0 removed · 1 issue moved to the next release.",
    );
    expect(removalNote(done([], null))).toBe("v1.0.0 removed.");
  });

  it("comes back at once when a closed release is reopened", () => {
    const closed = { ...repo, releases: [v110, v120] };
    const overlay = reopenedOverlay(v100, [1, 2], 200);
    const [shown] = withOverlays([closed], new Map([[key, overlay]]), 200);
    expect(shown?.releases?.map((r) => r.title)).toEqual(["v1.1.0", "v1.2.0", "v1.0.0"]);
    expect(shown?.releases?.[2]?.items.map((i) => i.number)).toEqual([3]);
    // Once the report has it, it is not shown twice.
    const [read] = withOverlays([repo], new Map([[key, overlay]]), 200);
    expect(read?.releases).toHaveLength(3);
  });
});

describe("a failed removal", () => {
  it("brings the row back as it was and says what was done", () => {
    let work = startWork(new Map(), "k", "remove", 0);
    work = stepWork(work, "k", { step: "move", done: 2, total: 4 });
    const progress = work.get("k")?.progress ?? null;
    work = endWork(work, "k");
    // No overlay was set: the view shows the report, the release still in it.
    expect(work.size).toBe(0);
    expect(withOverlays([repo], new Map(), 0)[0]).toBe(repo);
    expect(removalFailedText("v1.0.0", "delete", progress)).toBe(
      "v1.0.0 could not be removed. Check the access and try again. 2 issues had moved already and stay there.",
    );
    expect(removalFailedText("v1.0.0", "close", null)).toBe(
      "v1.0.0 could not be closed. Check the access and try again.",
    );
  });
});

describe("the autopilot's choice (row and menu alike)", () => {
  // The report still says "everything"; the person chose the next release.
  const all: ReleaseRepoView = { ...repo, focus: { choice: { kind: "all" }, active: false } };
  const shownFocus = (overlays: ReadonlyMap<string, FocusOverlay>, now: number) => {
    const [shown] = withFocus([all], overlays, now);
    if (shown === undefined) throw new Error("no repo");
    return shown;
  };

  it("shows at once in the row and the menu, marked while it is saved", () => {
    const shown = shownFocus(new Map([[all.key, { choice: { kind: "next" } }]]), 0);
    // The menu's check and the row read this one focus.
    expect(focusValue(shown.focus?.choice ?? { kind: "next" })).toBe("next");
    expect(focusShort(shown.focus)).toBe("v1.0.0");
  });

  it("holds after the save while the report is stale, then the report counts", () => {
    const saved = new Map([[all.key, { choice: { kind: "next" as const }, saved: 100 }]]);
    expect(shownFocus(saved, 200).focus?.choice.kind).toBe("next");
    const read: ReleaseRepoView = { ...all, focus: focusFor({ kind: "next" }, [v100, v110]) };
    const [confirmed] = withFocus([read], saved, 200);
    expect(confirmed).toBe(read);
    expect(shownFocus(saved, 101 + PENDING_MS)).toBe(all);
  });

  it("goes back to the stored choice when saving fails", () => {
    expect(shownFocus(new Map(), 0)).toBe(all);
    expect(focusShort(shownFocus(new Map(), 0).focus)).toBe("all issues");
  });

  it("works out a later release and a gone one as the core does", () => {
    expect(focusFor({ kind: "release", id: 2, title: "v1.1.0" }, [v100, v110])).toMatchObject({
      active: true,
      title: "v1.1.0",
    });
    expect(focusFor({ kind: "release", id: 9, title: "v9" }, [v100])).toMatchObject({
      fallback: true,
      title: "v1.0.0",
    });
    expect(focusFor({ kind: "next" }, [])).toMatchObject({ active: false });
  });
});

describe("removing in the browser demo", () => {
  it("streams its steps and says where the issues went", async () => {
    const report = releaseHandlers["release_status"]?.({}) as ReleaseReport;
    const first = report.repos[0];
    if (first === undefined) throw new Error("no repo");
    const next = first.release.releases?.find((r) => r.next === true);
    const later = first.release.releases?.find((r) => r.next !== true);
    if (next === undefined || later === undefined) throw new Error("no releases");
    const open = next.items.filter((i) => i.state !== "closed" && i.state !== "merged").length;
    const steps: unknown[] = [];
    const removal = (await demoRemoveRelease(
      {
        account: first.account_id,
        repo: first.full_name,
        request: {
          milestone: next.id,
          mode: "delete",
          open_to: { kind: "release", id: later.id },
          unlink_closed: false,
          delete_tag: false,
        },
      },
      (step) => steps.push(step),
      () => Promise.resolve(),
    )) as ReleaseRemoval;
    expect(removal).toMatchObject({ outcome: "done", moved_to: later.title });
    expect(steps.at(-1)).toEqual({ step: "milestone" });
    expect(steps.filter((s) => (s as { step: string }).step === "move")).toHaveLength(
      open === 0 ? 0 : open + 1,
    );
  });
});
