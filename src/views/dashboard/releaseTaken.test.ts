import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";

import {
  closedMilestone,
  discardable,
  stepIrreversible,
  takenStep,
  type ReleaseRun,
  type ReleaseStep,
  type StepRun,
  type StepState,
  type TagTaken,
} from "../../core/releaseRun";
import { setLanguage } from "../../i18n";
import { ReleaseRunDialog, takenText } from "./ReleaseRunDialogs";
import { runState } from "./ReleaseView";

const OLD = "d683b736824c40b7d5c84f70737308d91f16ac6a";
const HEAD = "5c8d12896a960f6d478327cc3a846f2384d7a1ea";

const TAKEN: TagTaken = {
  tag: "v1.5.0",
  commit: OLD,
  wanted: HEAD,
  date: "2026-11-16T09:00:00+01:00",
  behind: 350,
  release: null,
};

const STEPS: readonly ReleaseStep[] = [
  { kind: "close_milestone" },
  { kind: "notes" },
  { kind: "create_tag" },
  { kind: "create_release", draft: false },
];

function stepRun(step: ReleaseStep, state: StepState): StepRun {
  return {
    step,
    irreversible: stepIrreversible(step),
    summary: step.kind,
    state,
    result: state === "failed" ? `the tag v1.5.0 exists already (${OLD})` : "",
    attempts: state === "pending" ? 0 : 1,
  };
}

/** The release of the finding: milestone closed, notes done, tag step stuck at a taken tag. */
function stuck(taken: TagTaken = TAKEN, next: string | null = "v1.5.1"): ReleaseRun {
  const states: StepState[] = ["done", "done", "failed", "pending"];
  return {
    id: "run-1",
    event: {
      account: "a",
      repo: "owner/whispaste",
      milestone: { id: 5, title: "v1.5.0" },
      version: "v1.5.0",
      tag: "v1.5.0",
      at: "2026-11-19T10:00:00Z",
    },
    steps: STEPS.map((step, i) => {
      const run = stepRun(step, states[i] ?? "pending");
      return i === 2 ? { ...run, conflict: { taken, next } } : run;
    }),
    status: "failed",
    updated_at: "2026-11-19T10:00:00Z",
  };
}

const render = (run: ReleaseRun) =>
  renderToStaticMarkup(
    createElement(ReleaseRunDialog, {
      run,
      onChanged: () => undefined,
      onDiscarded: () => undefined,
      onClose: () => undefined,
    }),
  );

describe("a version whose tag exists already", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("is said plainly, with the date and how far behind, never a full commit", () => {
    setLanguage("en");
    expect(takenText(TAKEN)).toBe(
      "v1.5.0 exists already – made on 16 Nov, 350 commits older than the current state.",
    );
    expect(takenText({ ...TAKEN, behind: 1 })).toContain("1 commit older");
    expect(takenText({ ...TAKEN, date: null })).toBe(
      "v1.5.0 exists already – 350 commits older than the current state.",
    );
    expect(takenText({ ...TAKEN, behind: 0 })).toBe(
      "v1.5.0 exists already – made on 16 Nov, on a different commit.",
    );
    expect(takenText({ ...TAKEN, behind: null, date: "not a date" })).toBe(
      "v1.5.0 exists already, on a different commit.",
    );
    // The date in the person's language.
    setLanguage("de");
    expect(takenText(TAKEN)).toContain("16. Nov.");
    expect(takenText(TAKEN)).toContain("350 Commits");
  });

  it("names in the run row what the person can do", () => {
    setLanguage("en");
    expect(runState(stuck())).toBe("v1.5.0 exists already – pick a version or discard");
    const plain: ReleaseRun = {
      ...stuck(),
      steps: stuck().steps.map((s) => ({ ...s, conflict: null })),
    };
    expect(runState(plain)).toBe("Stuck at: Create the tag");
  });

  it("offers its three ways on instead of a retry, the commits only on hover", () => {
    setLanguage("en");
    const html = render(stuck());
    expect(html).toContain("Publish as v1.5.1");
    expect(html).toContain("Create the release for the existing tag");
    expect(html).toContain("Move the tag to the current state");
    expect(html).toContain("Skip");
    expect(html).not.toContain("Try again");
    expect(html).not.toContain(OLD);
    expect(html).not.toContain(HEAD);
    expect(html).toContain('title="Tag v1.5.0 points to d683b73, the current state is 5c8d128."');
    expect(html).toContain("Done already: Close the milestone, Release notes.");
    expect(html).toContain("Discard release");
  });

  it("with a release only offers another version and links it", () => {
    setLanguage("en");
    const released = { ...TAKEN, release: { draft: false, html_url: "https://x/r/v1.5.0" } };
    const html = render(stuck(released));
    expect(html).toContain("Publish as v1.5.1");
    expect(html).not.toContain("Create the release for the existing tag");
    expect(html).not.toContain("Move the tag");
    expect(html).toContain("v1.5.0 already has a published release.");
    expect(html).toContain('href="https://x/r/v1.5.0"');
  });

  it("keeps the plain retry for other failures", () => {
    setLanguage("en");
    const run = stuck();
    const plain: ReleaseRun = { ...run, steps: run.steps.map((s) => ({ ...s, conflict: null })) };
    const html = render(plain);
    expect(html).toContain("Try again");
    expect(html).not.toContain("Publish as");
  });
});

describe("discarding a run", () => {
  it("is offered for a failed or waiting run, reopening only when it closed the milestone", () => {
    const run = stuck();
    expect(discardable(run)).toBe(true);
    expect(discardable({ ...run, status: "pending" })).toBe(true);
    expect(discardable({ ...run, status: "running" })).toBe(false);
    expect(discardable({ ...run, status: "done" })).toBe(false);
    expect(closedMilestone(run)).toBe(true);
    const open = {
      ...run,
      steps: run.steps.map((s, i) => (i === 0 ? { ...s, state: "skipped" as const } : s)),
    };
    expect(closedMilestone(open)).toBe(false);
    expect(takenStep(run)).toMatchObject({ index: 2, next: "v1.5.1" });
    expect(takenStep({ ...run, status: "running" })).toBeNull();
  });

  it("is not offered while the run goes on", () => {
    setLanguage("en");
    const run = stuck();
    const html = render({
      ...run,
      status: "running",
      steps: run.steps.map((s, i) => (i === 2 ? { ...s, state: "running", conflict: null } : s)),
    });
    expect(html).not.toContain("Discard release");
  });
});
