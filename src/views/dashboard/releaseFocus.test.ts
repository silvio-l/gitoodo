import { beforeEach, describe, expect, it } from "vitest";
import type { IssueModel, PlannedRelease, ReleaseFocus, RepoModel } from "../../core/types";
import { setLanguage } from "../../i18n";
import { repoQueue } from "./workerGrid";
import {
  focusBlocked,
  focusHeld,
  focusNote,
  focusRowLine,
  focusTag,
  focusOptions,
  focusShort,
  focusValue,
  focusWait,
  focusWaitText,
} from "./releaseFocus";

function release(id: number, title: string, next = false): PlannedRelease {
  return { id, title, items: [], ...(next ? { next: true } : {}) };
}

const open = [release(1, "v1.0", true), release(2, "v1.1"), release(3, "v2.0")];

function repo(focus: ReleaseFocus | undefined, issues: Partial<IssueModel>[], name = "acme/atlas") {
  return {
    account_id: "acc",
    full_name: name,
    issues: issues.map((i) => ({ number: 1, title: "", readiness: "ready", score: 0, ...i })),
    release: { enabled: true, items: [], ...(focus === undefined ? {} : { focus }) },
  } as unknown as RepoModel;
}

const next: ReleaseFocus = { choice: { kind: "next" }, active: true, release_id: 1, title: "v1.0" };

describe("release focus (#1442)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("offers the next release by name, each later one, and everything", () => {
    const options = focusOptions(open, { kind: "next" });
    expect(options.map((o) => o.label)).toEqual([
      "Next release (v1.0)",
      "Only v1.1",
      "Only v2.0",
      "All issues",
    ]);
    expect(options.map((o) => o.value)).toEqual(["next", "release:2", "release:3", "all"]);
    expect(options[1]?.choice).toEqual({ kind: "release", id: 2, title: "v1.1" });
    // Without any release with a version, the choice is the plain next release or everything.
    expect(focusOptions([], { kind: "next" }).map((o) => o.label)).toEqual([
      "Next release",
      "All issues",
    ]);
  });

  it("keeps a chosen release that is closed now, so the select shows what is stored", () => {
    const gone = { kind: "release", id: 9, title: "v0.9" } as const;
    const options = focusOptions(open, gone);
    expect(options.find((o) => o.value === focusValue(gone))?.label).toBe("v0.9 (closed)");
    expect(options.at(-1)?.value).toBe("all");
  });

  it("says what the choice means only when it differs from it", () => {
    expect(focusNote(next)).toBeNull();
    expect(focusNote({ choice: { kind: "all" }, active: false })).toBeNull();
    expect(focusNote(undefined)).toBeNull();
    expect(
      focusNote({
        choice: { kind: "release", id: 9, title: "v0.9" },
        active: true,
        release_id: 1,
        title: "v1.0",
        fallback: true,
      }),
    ).toContain("v1.0");
    expect(focusNote({ choice: { kind: "next" }, active: true, unknown: true })).toContain(
      "can't be read",
    );
    expect(focusNote({ choice: { kind: "next" }, active: false })).toContain("No release open");
    expect(focusShort(next)).toBe("v1.0");
    expect(focusShort({ choice: { kind: "next" }, active: true })).toBe("the next release");
    expect(focusShort({ choice: { kind: "all" }, active: false })).toBe("all issues");
  });

  it("leaves issues outside the focus out of the queue and counts them in one line", () => {
    const model = repo(next, [
      { number: 1, score: 1 },
      { number: 2, score: 9, outside_focus: true },
      { number: 3, score: 5, outside_focus: true },
      // Held by a worker or still in triage: not waiting for the focus.
      { number: 4, outside_focus: true, lease: { host: "studio" } as never },
      { number: 5, outside_focus: true, triage_waiting: 1 },
    ]);
    // Triage goes first and is not limited by the focus.
    expect(repoQueue([model], null).map((e) => e.number)).toEqual([5, 1]);
    const wait = focusWait([model]);
    expect(wait).toEqual({ waiting: 2, title: "v1.0", repos: 1 });
    expect(wait === null ? "" : focusWaitText(wait)).toBe("Only v1.0 – 2 other issues wait");
  });

  it("says nothing without a limiting focus, and sums several repositories", () => {
    const all = repo({ choice: { kind: "all" }, active: false }, [{ number: 2 }]);
    expect(focusWait([all])).toBeNull();
    expect(focusWait([repo(next, [{ number: 1 }])])).toBeNull();
    const two = [
      repo(next, [{ number: 1, outside_focus: true }]),
      repo(next, [{ number: 2, outside_focus: true }], "acme/beta"),
    ];
    const wait = focusWait(two);
    expect(wait).toEqual({ waiting: 2, title: null, repos: 2 });
    expect(wait === null ? "" : focusWaitText(wait)).toBe(
      "Release focus in 2 repos – 2 other issues wait",
    );
  });

  it("says that nothing outside the release starts while nothing in it can, the next one too", () => {
    const held: ReleaseFocus = { ...next, held: true };
    expect(focusNote(held)).toBe(
      "Nothing in v1.0 can start right now – the autopilot starts nothing outside the release until something in it is ready again.",
    );
    const one = repo(held, [{ number: 4, outside_focus: true }]);
    expect(focusHeld([one])).toEqual([
      {
        key: "acc/acme/atlas",
        repo: null,
        title: "v1.0: nothing can start",
        sentence: "The autopilot stops until an issue of the release is ready.",
        overflow: false,
        urgent: null,
        roots: [],
        more: null,
      },
    ]);
    const other = repo(next, [{ number: 5 }], "acme/zephyr");
    expect(focusHeld([one, other]).map((h) => [h.repo, h.title])).toEqual([
      ["acme/atlas", "v1.0: nothing can start"],
    ]);
    expect(focusHeld([other])).toEqual([]);
    // A chosen later release holds the same way.
    const later: ReleaseFocus = {
      choice: { kind: "release", id: 2, title: "v1.1" },
      active: true,
      release_id: 2,
      title: "v1.1",
      held: true,
    };
    expect(focusHeld([repo(later, [])]).map((h) => h.title)).toEqual(["v1.1: nothing can start"]);
  });

  it("says under the release row why nothing starts and how it goes on", () => {
    const row = { focus: next, done: false, later: null, blocked: null };
    // Work can start: no line.
    expect(focusRowLine(row)).toBeNull();
    // Every member done: close it, then the later release or all issues.
    expect(focusRowLine({ ...row, done: true, later: "v1.1" })).toBe(
      "v1.0 is done – close the release, then work goes on with v1.1",
    );
    expect(focusRowLine({ ...row, done: true })).toBe(
      "v1.0 is done – close the release, then work goes on with all issues",
    );
    // Held: the reasons follow.
    const held: ReleaseFocus = { ...next, held: true };
    expect(focusRowLine({ ...row, focus: held, blocked: "held up by #2" })).toBe(
      "v1.0: nothing can start – the autopilot stops until an issue of the release is ready · held up by #2",
    );
    // Allowed to take the issues in no release meanwhile: the line says so.
    expect(
      focusRowLine({ ...row, focus: { ...held, overflow_allowed: true, overflow: true } }),
    ).toBe(
      "v1.0: nothing can start – meanwhile the autopilot takes ready issues in no release (allowed in the release settings)",
    );
    // "All issues", no release, unreadable milestones: nothing to say there.
    const all: ReleaseFocus = { choice: { kind: "all" }, active: false };
    expect(focusRowLine({ ...row, focus: all, done: true })).toBeNull();
    expect(focusRowLine({ ...row, focus: undefined, done: true })).toBeNull();
    expect(focusRowLine({ ...row, focus: { ...next, unknown: true }, done: true })).toBeNull();
    setLanguage("de");
    // The German line names the release to go on with as well.
    expect(focusRowLine({ ...row, done: true, later: "1.6.0" })).toMatch(/^v1\.0 .* 1\.6\.0 /);
  });

  it("tags a worker only on an issue the focus leaves out", () => {
    const model = repo(next, [
      { number: 1 },
      // A dependency in no release: in focus, no tag.
      { number: 3 },
      { number: 1988, outside_focus: true },
    ]);
    expect(focusTag(model, 1)).toBeNull();
    expect(focusTag(model, 3)).toBeNull();
    expect(focusTag(model, 1988)).toEqual({
      label: "outside the focus",
      hint: "#1988 is not part of v1.0, which the autopilot works on. The worker runs to its end and does not start again; the issue waits until the focus takes it in.",
    });
    // Without an active, readable focus nothing is outside.
    const all = repo({ choice: { kind: "all" }, active: false }, [
      { number: 1988, outside_focus: true },
    ]);
    expect(focusTag(all, 1988)).toBeNull();
    expect(
      focusTag(repo({ ...next, unknown: true }, [{ number: 2, outside_focus: true }]), 2),
    ).toBeNull();
    expect(focusTag(undefined, 2)).toBeNull();
    // whispaste #1843: the tag says the worker finishes but is not started again.
    for (const language of ["de", "es", "zh-Hans", "hi", "ar"] as const) {
      setLanguage(language);
      const hint = focusTag(model, 1988)?.hint ?? "";
      expect(hint).toContain("#1988");
      expect(hint).toContain("v1.0");
    }
    setLanguage("de");
    expect(focusTag(model, 1988)?.hint).toContain("danach nicht neu");
    setLanguage("en");
  });

  it("names what the open issues of a stuck release wait on", () => {
    const held: ReleaseFocus = { ...next, held: true };
    const item = (number: number, extra: object) => ({
      number,
      title: "",
      html_url: "",
      state: "open",
      reason: "milestone",
      ...extra,
    });
    const stuck = {
      ...repo(held, []),
      release: {
        enabled: true,
        focus: held,
        items: [],
        releases: [
          {
            id: 1,
            title: "v1.0",
            next: true,
            items: [
              item(161, { blockers: [2039] }),
              item(2039, { state: "in-progress" }),
              item(254, { blockers: [2160, 2161] }),
              item(2160, { state: "in-progress", reason: "dependency", blockers: [9] }),
              item(300, { state: "closed", blockers: [1] }),
            ],
          },
          { id: 2, title: "v1.1", items: [item(400, { blockers: [1] })] },
        ],
      },
    } as unknown as RepoModel;
    // Not every edge: the issues that hold the release up.
    expect(focusBlocked(stuck)).toBe("held up by #2039, #2160");
    const [card] = focusHeld([stuck]);
    expect(card?.roots).toEqual([
      { number: 2039, title: "", url: "", state: "In progress", holds: "holds up 1 more" },
      {
        number: 2160,
        title: "",
        url: "",
        state: "waits on #9 outside the release",
        holds: "holds up 1 more",
      },
    ]);
    expect(card?.more).toBeNull();
    // No release plan or nothing waiting: no line.
    expect(focusBlocked(repo(held, []))).toBeNull();
  });
});
