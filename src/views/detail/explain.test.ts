import { describe, expect, it } from "vitest";
import { blockExplanation, startsFolded, taskToDo } from "./explain";

const BLOCK = `<!-- gitoodo:questions v2 id="q1" kind="worker" -->
@me **Me**
The list is slow.
1. Cache it? (yes/no)
   Recommendation: yes
<!-- /gitoodo:questions -->`;

describe("blockExplanation (#949)", () => {
  it("returns the writer's text around the block, without the block and markers", () => {
    const entry = {
      body: "Issue text",
      comments: [
        { body: "older" },
        {
          body: `I measured 9 s on start.\n\n${BLOCK}\n\nLogs are attached.\n<!-- gitoodo:auto -->`,
        },
      ],
    };
    expect(blockExplanation(entry, "q1")).toBe("I measured 9 s on start.\n\nLogs are attached.");
  });

  it("reads the issue body when the block sits there, and is null without text around it", () => {
    expect(blockExplanation({ body: `Why: disks fill up.\n${BLOCK}`, comments: [] }, "q1")).toBe(
      "Why: disks fill up.",
    );
    expect(blockExplanation({ body: "x", comments: [{ body: BLOCK }] }, "q1")).toBeNull();
    expect(blockExplanation({ body: "x", comments: [{ body: "no block" }] }, "q1")).toBeNull();
  });
});

describe("startsFolded (#949)", () => {
  it("folds only a long explanation", () => {
    expect(startsFolded("Short note.")).toBe(false);
    expect(startsFolded("x".repeat(480))).toBe(false);
    expect(startsFolded("x".repeat(481))).toBe(true);
  });
});

describe("taskToDo (#949)", () => {
  it("takes a To do line in any language, bulleted or bold, newest comment first", () => {
    expect(taskToDo({ body: "Report\n\nTo do: Rotate the API key", comments: [] })).toBe(
      "Rotate the API key",
    );
    expect(
      taskToDo({ body: "To do: old", comments: [{ body: "- **Zu tun:** Schlüssel tauschen" }] }),
    ).toBe("Schlüssel tauschen");
    expect(taskToDo({ body: "**Por hacer**: firmar el contrato", comments: [] })).toBe(
      "firmar el contrato",
    );
  });

  it("is null without a To do line, even with an open checklist (it shows below)", () => {
    expect(
      taskToDo({ body: "Steps\n\n- [ ] Paste the key into the settings", comments: [] }),
    ).toBeNull();
    expect(taskToDo({ body: "Export report: 13 places replaced.", comments: [] })).toBeNull();
  });
});
