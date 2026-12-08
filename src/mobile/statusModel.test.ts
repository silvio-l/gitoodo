import { expect, it } from "vitest";
import { capabilitiesOf, implied, VERSION } from "./protocol";
import { repoName, stateTone, statusVersion, summaryTone } from "./statusModel";

it("shows the status page only on a desktop that lists it", () => {
  const sync = { version: "questions", caps: ["orchestrator", "status"], status: "s1" };
  expect(statusVersion(sync)).toBe("s1");
  expect(statusVersion({ ...sync, caps: ["orchestrator"] })).toBeNull();
  expect(statusVersion({ version: "questions", caps: ["status"] })).toBeNull();
  // A desktop before the window lists nothing: its version never implies the status page.
  expect(implied(VERSION)).not.toContain("status");
  expect(statusVersion({ version: "questions", status: "s1" })).toBeNull();
  expect(capabilitiesOf({ caps: ["status", "teleport"] }, VERSION)).toEqual(["status"]);
});

it("colours a state as the desktop does, never red", () => {
  expect(stateTone({ state: "running", restarting: false })).toBe("ok");
  expect(stateTone({ state: "running", restarting: true })).toBe("quiet");
  expect(stateTone({ state: "needs_you", restarting: false })).toBe("you");
  expect(stateTone({ state: "error", restarting: false })).toBe("error");
  for (const state of ["idle", "stopped", "off"] as const) {
    expect(stateTone({ state, restarting: false })).toBe("quiet");
  }
  expect(summaryTone({ summary: "needs" })).toBe("you");
  expect(summaryTone({ summary: "ok" })).toBe("ok");
  expect(summaryTone({ summary: "halted" })).toBe("quiet");
});

it("names a repository without its owner", () => {
  expect(repoName("owner/name")).toBe("name");
  expect(repoName("group/sub/name")).toBe("name");
  expect(repoName("name")).toBe("name");
});
