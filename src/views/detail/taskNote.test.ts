import { beforeEach, describe, expect, it, vi } from "vitest";
import { finishTask } from "../../core/api";
import { loadTaskNote, saveTaskNote, taskComment } from "./taskNote";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const TARGET = { account: "a", repo: "o/app", number: 838, kind: "issue" } as const;

describe("task comment (#838)", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue({ id: 1 });
  });

  it("hands back with the note as the person's instruction", async () => {
    const comment = taskComment(
      "hand_back",
      " Prüft das selbst, z. B. per Browserautomatisierung und den APIs ",
      "silvio",
    );
    expect(comment).toEqual({
      lead: "Back to the orchestrator.",
      note: "Prüft das selbst, z. B. per Browserautomatisierung und den APIs",
      label: "Instruction from @silvio",
    });
    await finishTask(TARGET, comment, "hand_back");
    expect(invoke.mock.calls).toEqual([
      [
        "finish_task",
        {
          ...TARGET,
          note: "Back to the orchestrator.",
          finish: "hand_back",
          remark: "Prüft das selbst, z. B. per Browserautomatisierung und den APIs",
          remarkLabel: "Instruction from @silvio",
        },
      ],
    ]);
  });

  it("sends no note and no label without a note", async () => {
    const comment = taskComment("hand_back", "  ", "silvio");
    expect(comment.lead).toBe("Done, back to the orchestrator.");
    await finishTask(TARGET, taskComment("done", "", undefined), { done: { close: true } });
    expect(invoke.mock.calls).toEqual([
      [
        "finish_task",
        {
          ...TARGET,
          note: "Done.",
          finish: { done: { close: true } },
          remark: null,
          remarkLabel: null,
        },
      ],
    ]);
  });

  it("labels a done note as a remark, without a login when it is unknown", () => {
    expect(taskComment("done", "Lief.", "maik")).toEqual({
      lead: "Done.",
      note: "Lief.",
      label: "Note from @maik",
    });
    expect(taskComment("hand_back", "x", undefined).label).toBe("Instruction");
    expect(taskComment("done", "x", "").label).toBe("Note");
  });

  it("writes the fixed lines in the language on the forge and keeps the note (#980)", () => {
    expect(taskComment("done", "Lief.", "maik", "de")).toEqual({
      lead: "Erledigt.",
      note: "Lief.",
      label: "Anmerkung von @maik",
    });
    expect(taskComment("hand_back", "", "maik", "es").lead).toBe(
      "Hecho, de vuelta al orquestador.",
    );
    expect(taskComment("hand_back", "x", undefined, "ar").label).toBe("تعليمات");
  });

  it("keeps the draft per issue until it is emptied", () => {
    const one = { account: "a", repo: "o/app", number: 1 };
    const two = { account: "a", repo: "o/app", number: 2 };
    saveTaskNote(one, "first");
    saveTaskNote(two, "second");
    expect(loadTaskNote(one)).toBe("first");
    expect(loadTaskNote(two)).toBe("second");
    saveTaskNote(one, "  ");
    expect(loadTaskNote(one)).toBe("");
    expect(loadTaskNote(two)).toBe("second");
  });
});
