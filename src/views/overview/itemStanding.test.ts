import { describe, expect, it } from "vitest";
import type { IssueModel, RepoModel } from "../../core/types";

type OrchestratorRepoState = RepoModel["state"];
import { setLanguage } from "../../i18n";
import { itemStanding, standingText, withCreated, type NewTask } from "./itemStanding";
import { itemStub } from "./itemThread";

const scope = { account: "acc", repo: "acme/atlas" };

function repo(state: OrchestratorRepoState, issues: Partial<IssueModel>[]): RepoModel {
  return {
    account_id: "acc",
    full_name: "acme/atlas",
    state,
    issues: issues.map((i) => ({
      number: 1,
      title: "",
      readiness: "in-progress",
      score: 0,
      ...i,
    })),
  } as unknown as RepoModel;
}

// The queue the user saw (marketcrow): four ready issues, the new one third by score.
const queue = (state: OrchestratorRepoState) =>
  repo(state, [
    { number: 31, readiness: "ready", score: 300 },
    { number: 12, readiness: "ready", score: 200 },
    { number: 37, readiness: "ready", score: 150 },
    { number: 4, readiness: "ready", score: 100 },
    { number: 6, readiness: "in-progress", lease: { worker: "w" } as never },
  ]);

describe("itemStanding", () => {
  it("names the place in the queue the dispatcher works through", () => {
    expect(itemStanding([queue("active")], scope, 37, false)).toEqual({
      kind: "queued",
      place: 3,
      count: 4,
    });
    setLanguage("de");
    expect(standingText({ kind: "queued", place: 3, count: 4 })).toContain("Platz 3 von 4");
    setLanguage("en");
    expect(standingText({ kind: "queued", place: 3, count: 4 })).toContain("place 3 of 4");
  });

  it("calls a just created issue new until the classifier has read it", () => {
    expect(itemStanding([queue("active")], scope, 38, true)).toEqual({ kind: "intake" });
    expect(itemStanding([], scope, 38, true)).toEqual({ kind: "intake" });
    // An issue nobody just created and the read model does not know: nothing to say.
    expect(itemStanding([queue("active")], scope, 38, false)).toBeNull();
  });

  it("says that a paused autopilot will not start it", () => {
    expect(itemStanding([queue("paused")], scope, 37, false)).toEqual({ kind: "paused" });
    expect(itemStanding([queue("paused")], scope, 38, true)).toEqual({ kind: "paused" });
    expect(itemStanding([queue("paused")], scope, 6, false)).toBeNull();
  });

  it("says nothing where no autopilot works or the issue is not waiting", () => {
    expect(itemStanding([queue("off")], scope, 37, true)).toBeNull();
    expect(itemStanding([queue("observed")], scope, 37, false)).toBeNull();
    expect(itemStanding([queue("active")], scope, 6, false)).toBeNull();
  });

  it("leaves an issue waiting for a machine to the queue's own group", () => {
    const model = repo("active", [
      { number: 1, readiness: "ready", score: 9 },
      { number: 2, readiness: "ready", score: 5, host_wait: { reason: "offline" } as never },
    ]);
    expect(itemStanding([model], scope, 2, false)).toBeNull();
    expect(itemStanding([model], scope, 1, false)).toEqual({ kind: "queued", place: 1, count: 1 });
  });
});

describe("withCreated", () => {
  const created: NewTask = {
    ...scope,
    number: 37,
    title: "Drei Prototypen",
    url: "https://forge.example/acme/atlas/issues/37",
    at: 1_000,
  };

  it("lists the new issue on top until the sync has it", () => {
    const older = { ...itemStub("acc", "acme/atlas", 12), updated: 500 };
    const items = withCreated([older], created, scope);
    expect(items.map((i) => i.number)).toEqual([37, 12]);
    expect(items[0]).toMatchObject({
      title: "Drei Prototypen",
      url: created.url,
      bucket: "open",
      updated: 1_000,
    });
  });

  it("gives way to the synced issue and stays out of other repositories", () => {
    const synced = [{ ...itemStub("acc", "acme/atlas", 37), title: "synced" }];
    expect(withCreated(synced, created, scope)).toBe(synced);
    expect(withCreated([], created, { account: "acc", repo: "other/repo" })).toEqual([]);
    expect(withCreated([], null, scope)).toEqual([]);
  });
});
