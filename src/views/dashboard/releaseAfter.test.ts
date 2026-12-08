// What follows "Release abschließen": the closed release leaves the view as soon as its run closed
// the milestone (not with the classifier's next poll), the release after it becomes the one the
// autopilot works on, a run that ended reads the report again, and "Wie geht es weiter?" pauses the autopilot
// unless the person goes straight on.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeAll, describe, expect, it } from "vitest";

import type { RepoState } from "../../core/api";
import type { ReleaseRun, StepRun, StepState } from "../../core/releaseRun";
import type { PlannedRelease, ReleaseItem } from "../../core/types";
import { setLanguage } from "../../i18n";
import { releaseProgress, type ReleaseRepoView } from "./release";
import { nextAfter, pausedAfter, runEnded, runStatuses } from "./releaseAfter";
import { overlayKey, runOverlays, withOverlays } from "./releaseChip";
import { ReleaseCompleteDialog } from "./ReleaseRunDialogs";

beforeAll(() => {
  setLanguage("en");
});

const NOW = Date.parse("2026-11-24T16:01:05Z");

function item(number: number, state: ReleaseItem["state"] = "closed"): ReleaseItem {
  return { number, title: `Issue ${String(number)}`, html_url: "u", state, reason: "milestone" };
}

function step(kind: "close_milestone" | "create_tag", state: StepState): StepRun {
  return {
    step: { kind },
    irreversible: kind === "create_tag",
    summary: kind,
    state,
    result: "",
    attempts: state === "pending" ? 0 : 1,
  };
}

/** A run of `account`/`repo` completing milestone `id` ("1.5.5"); its close step in `closed`. */
function run(
  id: string,
  closed: StepState,
  extra: {
    status?: ReleaseRun["status"];
    paused?: boolean;
    repo?: string;
    milestone?: number;
  } = {},
): ReleaseRun {
  return {
    id,
    event: {
      account: "acc",
      repo: extra.repo ?? "o/app",
      milestone: { id: extra.milestone ?? 7, title: "1.5.5" },
      version: "1.5.5",
      tag: "v1.5.5",
      at: "2026-11-24T16:01:00Z",
      ...(extra.paused === undefined ? {} : { paused_autopilot: extra.paused }),
    },
    steps: [step("close_milestone", closed), step("create_tag", "pending")],
    status: extra.status ?? "running",
    updated_at: "2026-11-24T16:01:05Z",
  };
}

const done155: PlannedRelease = { id: 7, title: "1.5.5", next: true, items: [item(1), item(2)] };
const next160: PlannedRelease = { id: 8, title: "1.6.0", items: [item(3, "open")] };
const later170: PlannedRelease = { id: 9, title: "1.7.0", items: [item(4, "open")] };

/** o/app as the report still has it: 1.5.5 open, next and worked on, all of it done. */
function report(focus?: ReleaseRepoView["focus"]): ReleaseRepoView {
  return {
    key: "acc/o/app",
    accountId: "acc",
    fullName: "o/app",
    items: done155.items,
    progress: releaseProgress(done155.items),
    releases: [done155, next160, later170],
    ...(focus === undefined ? {} : { focus }),
  };
}

const onNext: ReleaseRepoView["focus"] = {
  choice: { kind: "next" },
  active: true,
  release_id: 7,
  title: "1.5.5",
};

describe("a release whose run closed its milestone", () => {
  it("leaves the view before the report has it closed", () => {
    const overlays = runOverlays([run("r", "done")], new Map());
    expect([...overlays]).toEqual([[overlayKey("acc/o/app", 7), { closed: true }]]);
    const [shown] = withOverlays([report(onNext)], overlays, NOW);
    expect(shown?.releases?.map((r) => r.title)).toEqual(["1.6.0", "1.7.0"]);
    expect(shown?.releases?.[0]?.next).toBe(true);
    expect(shown?.items.map((i) => i.number)).toEqual([3]);
  });

  it("makes the next release the one the autopilot works on", () => {
    const [shown] = withOverlays([report(onNext)], runOverlays([run("r", "done")], new Map()), NOW);
    expect(shown?.focus).toEqual({
      choice: { kind: "next" },
      active: true,
      release_id: 8,
      title: "1.6.0",
    });
  });

  it("falls back to the next one when the person had chosen the closed one", () => {
    const chosen: ReleaseRepoView["focus"] = {
      choice: { kind: "release", id: 7, title: "1.5.5" },
      active: true,
      release_id: 7,
      title: "1.5.5",
      overflow_allowed: true,
    };
    const [shown] = withOverlays([report(chosen)], runOverlays([run("r", "done")], new Map()), NOW);
    expect(shown?.focus).toMatchObject({ release_id: 8, fallback: true, overflow_allowed: true });
  });

  it("takes every issue once no release is left", () => {
    const only: ReleaseRepoView = { ...report(onNext), releases: [done155] };
    const [shown] = withOverlays([only], runOverlays([run("r", "done")], new Map()), NOW);
    expect(shown?.releases).toBeUndefined();
    expect(shown?.focus).toEqual({ choice: { kind: "next" }, active: false });
  });

  it("keeps a focus on another release", () => {
    const other: ReleaseRepoView["focus"] = {
      choice: { kind: "release", id: 9, title: "1.7.0" },
      active: true,
      release_id: 9,
      title: "1.7.0",
    };
    const [shown] = withOverlays([report(other)], runOverlays([run("r", "done")], new Map()), NOW);
    expect(shown?.focus).toBe(other);
  });

  it("stays while the milestone is not closed yet, and leaves an edit made here alone", () => {
    const none = new Map();
    expect(runOverlays([run("r", "running"), run("s", "failed")], none)).toBe(none);
    const edited = new Map([[overlayKey("acc/o/app", 7), { title: "1.5.6", saved: NOW }]]);
    expect(runOverlays([run("r", "done")], edited)).toBe(edited);
  });
});

describe("a run that ends", () => {
  it("is seen once, when it was pending or running before", () => {
    const before = runStatuses([run("r", "done", { status: "running" })]);
    expect(runEnded(before, [run("r", "done", { status: "done" })])).toBe(true);
    expect(
      runEnded(runStatuses([run("r", "done", { status: "done" })]), [
        run("r", "done", { status: "done" }),
      ]),
    ).toBe(false);
    // A run met for the first time already done ended earlier.
    expect(runEnded(new Map(), [run("r", "done", { status: "done" })])).toBe(false);
    expect(runEnded(before, [run("r", "done", { status: "failed" })])).toBe(false);
  });
});

describe("the autopilot paused with the completion", () => {
  const paused = new Map<string, RepoState>([["acc/o/app", "paused"]]);

  it("names the release it was paused after while it stays paused", () => {
    const runs = [run("r", "done", { paused: true, status: "done" })];
    expect([...pausedAfter(runs, paused)]).toEqual([["acc/o/app", { version: "1.5.5", run: "r" }]]);
    expect(pausedAfter(runs, new Map([["acc/o/app", "active"]])).size).toBe(0);
  });

  it("counts only the newest run of a repository, once its milestone is closed", () => {
    const newer = run("n", "done", { status: "done" });
    const older = run("o", "done", { paused: true, status: "done" });
    expect(pausedAfter([newer, older], paused).size).toBe(0);
    expect(pausedAfter([run("r", "running", { paused: true })], paused).size).toBe(0);
  });

  it("goes on with the release after the completed one", () => {
    expect(nextAfter([done155, next160, later170], 7)?.title).toBe("1.6.0");
    expect(nextAfter([next160, done155], 7)?.title).toBe("1.6.0");
    expect(nextAfter([done155], 7)).toBeNull();
  });
});

describe("Danach in the completion dialog", () => {
  function dialog(autopilot: "active" | "paused" | null, next: string | null = "1.6.0"): string {
    return renderToStaticMarkup(
      createElement(ReleaseCompleteDialog, {
        target: { key: "acc/o/app", accountId: "acc", fullName: "o/app" },
        release: { id: 7, title: "1.5.5" },
        autopilot,
        next,
        onStarted: () => undefined,
        onClose: () => undefined,
      }),
    );
  }

  it("pauses the autopilot unless the person goes straight on", () => {
    const html = dialog("active");
    expect(html).toContain('data-testid="release-complete-after"');
    expect(html).toContain("What happens next?");
    expect(html).toMatch(/data-testid="release-complete-after-pause"[^>]*checked=""/);
    expect(html).not.toMatch(/data-testid="release-complete-after-continue"[^>]*checked=""/);
    expect(html).toContain("Pause the autopilot");
    expect(html).toContain("You start the next release yourself when you are ready.");
    expect(html).toContain("Go straight on with 1.6.0");
    expect(html).toContain("The autopilot starts new workers as soon as 1.5.5 is closed.");
  });

  it("goes on with every issue when no release follows", () => {
    expect(dialog("active", null)).toContain("Go straight on with all issues");
  });

  it("says in one line that a paused autopilot stays paused", () => {
    const html = dialog("paused");
    expect(html).not.toContain('data-testid="release-complete-after"');
    expect(html).toContain("The autopilot is paused and stays paused after completing.");
  });

  it("asks nothing where the autopilot does not work", () => {
    const html = dialog(null);
    expect(html).not.toContain("release-complete-after");
  });
});
