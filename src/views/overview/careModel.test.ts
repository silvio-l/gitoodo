import { describe, expect, it } from "vitest";
import type { CareState } from "../../core/api";
import { careView, doneKey, wantOf } from "./careModel";

function state(over: Partial<CareState> = {}): CareState {
  return {
    open: true,
    order: null,
    refusal: null,
    may_change: true,
    labels: [],
    care_label: "gitoodo:care",
    ...over,
  };
}

describe("careView", () => {
  it("offers the handover with the merge choice off by default", () => {
    const view = careView(state());
    expect(view).toEqual({
      status: "pullCare.notHanded",
      reason: null,
      actions: ["handOver"],
      mergeChoice: true,
      rightsHint: false,
      orphan: null,
    });
    // Without the explicit choice the person merges.
    expect(wantOf("handOver", false)).toBe("person");
    expect(wantOf("handOver", true)).toBe("gitoodo");
  });

  it("shows who merges a handed-over pull request and offers the other choice and withdrawal", () => {
    expect(careView(state({ order: "person" }))).toMatchObject({
      status: "pullCare.byPerson",
      actions: ["mergeByGitoodo", "withdraw"],
      mergeChoice: false,
    });
    expect(careView(state({ order: "gitoodo" }))).toMatchObject({
      status: "pullCare.byGitoodo",
      actions: ["mergeByPerson", "withdraw"],
    });
    expect(wantOf("mergeByGitoodo", false)).toBe("gitoodo");
    expect(wantOf("mergeByPerson", true)).toBe("person");
    expect(wantOf("withdraw", true)).toBeNull();
  });

  it("says why an unsuitable pull request cannot be handed over", () => {
    expect(careView(state({ refusal: "draft" }))).toEqual({
      status: "pullCare.notPossible",
      reason: "pullCare.reasonDraft",
      actions: [],
      mergeChoice: false,
      rightsHint: false,
      orphan: null,
    });
    expect(careView(state({ refusal: "fork" }))?.reason).toBe("pullCare.reasonFork");
    expect(careView(state({ refusal: "no_write_access" }))?.reason).toBe(
      "pullCare.reasonNoWriteAccess",
    );
    // A deleted author's pull request, labelled by someone without write access.
    expect(careView(state({ order: "person", refusal: "author_gone" }))).toMatchObject({
      status: "pullCare.labelRefused",
      reason: "pullCare.reasonAuthorGone",
      actions: ["withdraw"],
    });
    expect(careView(state({ refusal: "unknown_author" }))?.reason).toBe(
      "pullCare.reasonUnknownAuthor",
    );
  });

  it("says what Gitoodo did with an orphaned pull request (#2604)", () => {
    expect(careView(state({ order: "gitoodo", orphan: "adopted" }))?.orphan).toEqual({
      label: "repoItems.orphanAdopted",
      hint: "repoItems.orphanAdoptedHint",
    });
    expect(careView(state({ orphan: "asked" }))?.orphan?.label).toBe("repoItems.orphanAsked");
    // Left by the person's decision: the handover stays on offer.
    expect(careView(state({ orphan: "left" }))).toMatchObject({
      actions: ["handOver"],
      orphan: { label: "repoItems.orphanLeft", hint: "repoItems.orphanLeftHint" },
    });
    expect(careView(state())?.orphan).toBeNull();
  });

  it("lets a refused label be taken off", () => {
    expect(careView(state({ order: "person", refusal: "draft" }))).toMatchObject({
      status: "pullCare.labelRefused",
      reason: "pullCare.reasonDraft",
      actions: ["withdraw"],
    });
  });

  it("names a worker's pull request as looked after anyway", () => {
    expect(careView(state({ refusal: "worker_pull" }))).toEqual({
      status: "pullCare.workerPull",
      reason: null,
      actions: [],
      mergeChoice: false,
      rightsHint: false,
      orphan: null,
    });
  });

  it("shows the state without actions to a person without write access", () => {
    expect(careView(state({ may_change: false }))).toMatchObject({
      status: "pullCare.notHanded",
      actions: [],
      mergeChoice: false,
      rightsHint: true,
    });
    expect(careView(state({ may_change: false, order: "gitoodo" }))).toMatchObject({
      status: "pullCare.byGitoodo",
      actions: [],
      rightsHint: true,
    });
    // Nothing anybody could do: no hint about rights either.
    expect(careView(state({ may_change: false, refusal: "fork" }))?.rightsHint).toBe(false);
  });

  it("shows nothing for a pull request that is no longer open", () => {
    expect(careView(state({ open: false }))).toBeNull();
  });

  it("confirms each action in its own words", () => {
    expect(doneKey("handOver", false)).toBe("pullCare.doneHanded");
    expect(doneKey("handOver", true)).toBe("pullCare.doneHandedMerge");
    expect(doneKey("withdraw", false)).toBe("pullCare.doneWithdrawn");
  });
});
