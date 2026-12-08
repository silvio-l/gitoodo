import { describe, expect, it } from "vitest";

import type { PlannedRelease, ReleaseItem, ReleaseItemState } from "../../core/types";
import { repoPulse } from "./releasePulse";
import type { ReleaseBranch } from "./releaseTree";

let next = 1;

function items(state: ReleaseItemState, count: number): ReleaseItem[] {
  return Array.from({ length: count }, () => {
    const number = next++;
    return { number, title: `#${String(number)}`, html_url: "", state, reason: "milestone" };
  });
}

function branch(id: number, title: string, list: readonly ReleaseItem[]): ReleaseBranch {
  const release: PlannedRelease = { id, title, items: list };
  return { kind: "release", id: `r${String(id)}`, release, next: id === 1, items: list };
}

describe("repoPulse", () => {
  it("skips a finished release for the bar and names it as waiting (#2670)", () => {
    // The shape of the case in the issue: 0.1.0 done but not completed, 0.2.0 with 87 open.
    const done = branch(1, "0.1.0", items("merged", 543));
    const coming = branch(2, "0.2.0", [...items("open", 85), ...items("in-progress", 2)]);
    const loose = [...items("open", 4), ...items("in-progress", 2)];
    const model = repoPulse([done, coming], loose);
    expect(model.pulse).toBe(coming);
    expect(model.finished).toEqual([done]);
    expect(model.restNone).toBe(6);
    expect(model.restLater).toBe(0);
    expect(
      model.places.map((p) => [p.branch?.release?.title ?? null, p.open, p.inProgress]),
    ).toEqual([
      ["0.1.0", 0, 0],
      ["0.2.0", 85, 2],
      [null, 4, 2],
    ]);
  });

  it("shows the next release while it has open work and counts the later ones apart", () => {
    const first = branch(1, "1.6.0", [...items("merged", 337), ...items("open", 106)]);
    const later = branch(2, "1.7.0", items("open", 5));
    const model = repoPulse([first, later], []);
    expect(model.pulse).toBe(first);
    expect(model.finished).toEqual([]);
    expect(model.restLater).toBe(5);
    expect(model.restNone).toBe(0);
  });

  it("keeps a finished release on the bar while no other release has open work", () => {
    const done = branch(1, "0.1.0", items("closed", 3));
    const empty = branch(2, "0.2.0", []);
    const model = repoPulse([done, empty], items("open", 2));
    expect(model.pulse).toBe(done);
    expect(model.finished).toEqual([done]);
    expect(model.restNone).toBe(2);
    expect(model.places).toHaveLength(2);
  });

  it("shows no bar when no release has anything in it", () => {
    const model = repoPulse([branch(1, "0.1.0", [])], items("open", 1));
    expect(model.pulse).toBeNull();
    expect(model.finished).toEqual([]);
  });

  it("counts a dependency, another repo's item and an issue listed twice only once", () => {
    const [member] = items("open", 1);
    if (member === undefined) throw new Error("no item");
    const pulled: ReleaseItem = { ...member, number: 999, reason: "dependency" };
    const foreign: ReleaseItem = { ...member, number: 998, repo: "o/lib" };
    const release = branch(1, "1.0.0", [member, pulled]);
    const model = repoPulse([release], [foreign, member, member]);
    expect(model.places[0]?.open).toBe(1);
    expect(model.restNone).toBe(1);
  });
});
