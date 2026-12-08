import { expect, it } from "vitest";
import { pilotLabel, repositoryVersion } from "./repositoryModel";

it("shows repositories only in orchestrator mode on a capable desktop", () => {
  const sync = { version: "questions", caps: ["orchestrator"] };
  expect(repositoryVersion(sync)).toBeNull();
  expect(repositoryVersion({ ...sync, orchestrator: "rev" })).toBe("rev");
  expect(repositoryVersion({ ...sync, caps: [], orchestrator: "rev" })).toBeNull();
});

it("distinguishes a paused repository from one whose autopilot was never switched on", () => {
  const repo = { account: "a", repo: "owner/name", running: 0, autopilot: false };
  expect(pilotLabel({ ...repo, state: "observed" })).toBe("pilotObserved");
  expect(pilotLabel({ ...repo, state: "paused" })).toBe("pilotPaused");
  expect(pilotLabel({ ...repo, state: "active", autopilot: true })).toBe("pilotOn");
});
