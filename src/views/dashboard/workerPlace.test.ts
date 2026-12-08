import { afterEach, describe, expect, it } from "vitest";
import type { IssueModel } from "../../core/types";
import { setLanguage } from "../../i18n";
import { workerNote } from "./workerPlace";

const issue = {
  number: 203,
  title: "x",
  html_url: "https://forge.example/o/r/issues/203",
  labels: [],
  readiness: "in-progress",
  dependencies: [],
  cycle: false,
  score: 1,
} as IssueModel;

afterEach(() => {
  setLanguage("system");
});

describe("workerNote value (#1103)", () => {
  it('gives the host alone under the sheet\'s "In Arbeit bei"', () => {
    setLanguage("de");
    const note = workerNote(issue, "mac-mini", 0);
    expect(note?.value).toBe("mac-mini");
    expect(note?.text).toBe("läuft auf mac-mini");
  });
  it("names the local machine without a verb", () => {
    setLanguage("de");
    expect(workerNote(issue, "local", 0)?.value).toBe("diesem Gerät");
  });
  it("explains why an orphaned in-progress issue has no worker (#2415)", () => {
    setLanguage("de");
    const noLease = workerNote(issue, undefined, 1_000);
    expect(noLease).toEqual({
      text: "„in Arbeit“, aber kein Worker",
      value: "„in Arbeit“, aber kein Worker (ohne Reservierung)",
      stale: true,
    });
    const ended = workerNote(
      {
        ...issue,
        lease: {
          worker: "w",
          host: "local",
          expires_at: "2026-11-27T14:00:00Z",
          active: true,
          ours: true,
        },
      },
      undefined,
      Date.parse("2026-11-27T11:00:00Z"),
    );
    expect(ended?.value).toBe("„in Arbeit“, aber kein Worker (Worker beendet)");
  });
  it("returns null for an in-review issue without a running worker (#2415)", () => {
    setLanguage("de");
    expect(workerNote({ ...issue, readiness: "in-review" }, undefined, 1_000)).toBeNull();
  });
});
