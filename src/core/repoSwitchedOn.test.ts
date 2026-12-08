import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { adoptRepo, onRepoSwitchedOn, setRepoState } = await import("./api");

// The setup check (#942) runs after every add or switch-on, wherever it was made.
describe("repo switched on", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue(undefined);
  });

  it("tells the listeners after an add or a switch-on, never after a pause or a failure", async () => {
    const heard: string[] = [];
    const stop = onRepoSwitchedOn((account, repo) => heard.push(`${account}/${repo}`));
    await setRepoState("a", "acme/one", "active");
    await setRepoState("a", "acme/two", "paused");
    await setRepoState("a", "acme/three", "observed");
    await adoptRepo("a", "acme/four", "paused", "ask");
    invoke.mockRejectedValueOnce(new Error("refused"));
    await expect(setRepoState("a", "acme/five", "active")).rejects.toThrow();
    stop();
    await setRepoState("a", "acme/six", "active");
    expect(heard).toEqual(["a/acme/one", "a/acme/four"]);
  });
});
