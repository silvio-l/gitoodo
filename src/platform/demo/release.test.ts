import { describe, expect, it } from "vitest";

import type { ReadModel, ReleaseReport } from "../../core/types";
import { releaseHandlers } from "./release";

const call = (name: string, args: Record<string, unknown> = {}): unknown => {
  const handler = releaseHandlers[name];
  if (handler === undefined) throw new Error(name);
  return handler(args);
};

describe("release management in the browser demo", { timeout: 20_000 }, () => {
  const report = () => call("release_status") as ReleaseReport;
  const first = () => {
    const repo = report().repos[0];
    if (repo === undefined) throw new Error("no repo");
    return repo;
  };
  const args = () => ({ account: first().account_id, repo: first().full_name });

  it("plans several releases, the next one first", () => {
    expect(first().release.releases?.map((r) => [r.title, r.next])).toEqual([
      ["v1.4.0", true],
      ["v1.5.0", false],
    ]);
  });

  it("creates a release from the suggestion and refuses a taken version", () => {
    const suggestion = call("version_suggest", { ...args(), newRelease: true }) as {
      suggestion: { version: string };
    };
    expect(suggestion.suggestion.version).toBe("v1.6.0");
    const created = call("release_create", { ...args(), title: "v1.6.0" }) as { next: boolean };
    expect(created.next).toBe(false);
    expect(() => call("release_create", { ...args(), title: "V1.6.0" })).toThrow();
    expect(first().release.releases?.map((r) => r.title)).toContain("v1.6.0");
  });

  it("moves an issue into a later release, shows it on the issue and takes it out", () => {
    const model = () => call("orchestrator_read_model") as ReadModel;
    const repo = model().repos.find((r) => r.full_name === first().full_name);
    const issue = repo?.issues.find((i) => i.release_title === undefined);
    if (issue === undefined) throw new Error("no free issue");
    const later = first().release.releases?.find((r) => r.title === "v1.5.0");
    if (later === undefined) throw new Error("no later release");
    call("release_assign", {
      ...args(),
      numbers: [issue.number],
      to: { kind: "release", id: later.id },
    });
    const moved = () =>
      model()
        .repos.find((r) => r.full_name === first().full_name)
        ?.issues.find((i) => i.number === issue.number);
    expect(moved()?.release_title).toBe("v1.5.0");
    expect(
      first()
        .release.releases?.find((r) => r.id === later.id)
        ?.items.map((i) => i.number),
    ).toContain(issue.number);
    call("release_assign", { ...args(), numbers: [issue.number], to: { kind: "none" } });
    expect(moved()?.release_title).toBeUndefined();
  });
});
