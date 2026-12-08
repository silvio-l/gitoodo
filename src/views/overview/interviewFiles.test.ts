import { describe, expect, it } from "vitest";
import { demoInterviewRound } from "../../platform/demo/ideaInterview";
import {
  INTERVIEW_ACCEPT,
  INTERVIEW_MAX_FILES,
  INTERVIEW_MAX_IMAGE_BYTES,
  INTERVIEW_MAX_TEXT_BYTES,
  INTERVIEW_MAX_TOTAL_BYTES,
  carryFiles,
  interviewKind,
  interviewRefusalText,
  linkFiles,
  roundFiles,
  takeInterviewFiles,
} from "./interviewFiles";
import { LINK_SCHEME, MAX_FILES, type TaskFile } from "./taskFiles";

const NOW = new Date(2026, 10, 24, 9, 30, 5);
const file = (name: string, type: string, size: number) => ({ name, type, size });
const held = (name: string, size: number, kind: TaskFile["kind"] = "png"): TaskFile => ({
  id: `f-${name}`,
  name,
  size,
  kind,
  data: "AAAA",
  preview: kind === "text" ? null : `data:image/${kind};base64,AAAA`,
});

describe("files of the idea interview (#2062)", () => {
  it("takes images and small text files, not PDF, SVG or programs", () => {
    expect(interviewKind("shot.png", "image/png")).toBe("png");
    expect(interviewKind("photo.JPG", "")).toBe("jpeg");
    expect(interviewKind("notes.md", "text/markdown")).toBe("text");
    expect(interviewKind("config.yaml", "")).toBe("text");
    expect(interviewKind("data.csv", "text/csv")).toBe("text");
    expect(interviewKind("plan.pdf", "application/pdf")).toBeNull();
    expect(interviewKind("logo.svg", "image/svg+xml")).toBeNull();
    expect(interviewKind("tool.exe", "")).toBeNull();
    expect(interviewKind(".md", "")).toBeNull();
    expect(INTERVIEW_ACCEPT).toContain(".yaml");
    expect(INTERVIEW_ACCEPT).not.toContain("pdf");
  });

  it("refuses what is over the limits and names why", () => {
    const { taken, refused } = takeInterviewFiles(
      [
        file("image.png", "image/png", 1000),
        file("big.png", "image/png", INTERVIEW_MAX_IMAGE_BYTES + 1),
        file("long.md", "", INTERVIEW_MAX_TEXT_BYTES + 1),
        file("empty.txt", "", 0),
        file("plan.pdf", "application/pdf", 10),
        file("notes.md", "", 10),
      ],
      [held("notes.md", 5, "text")],
      NOW,
    );
    // A pasted screenshot gets a dated name; a second notes.md is told apart.
    expect(taken.map((t) => [t.name, t.kind])).toEqual([
      ["screenshot-2026-11-24-093005.png", "png"],
      ["notes-2.md", "text"],
    ]);
    expect(refused.map((r) => r.reason)).toEqual([
      "image_too_large",
      "text_too_large",
      "empty",
      "unsupported_type",
    ]);
    expect(interviewRefusalText("text_too_large")).toBe("interview.fileTextTooLarge");

    const full = Array.from({ length: INTERVIEW_MAX_FILES }, (_, i) => held(`${String(i)}.png`, 1));
    expect(takeInterviewFiles([file("a.png", "image/png", 1)], full, NOW).refused).toEqual([
      { name: "a.png", reason: "too_many" },
    ]);
    const heavy = [held("a.png", INTERVIEW_MAX_TOTAL_BYTES - 10)];
    expect(takeInterviewFiles([file("b.png", "image/png", 11)], heavy, NOW).refused).toEqual([
      { name: "b.png", reason: "total_too_large" },
    ]);
  });

  it("sends every file with each round, by name and data only", () => {
    expect(roundFiles([held("a.png", 3)])).toEqual([{ name: "a.png", data: "AAAA" }]);
  });

  it("carries the files into the task by the task's rules and links them", () => {
    const files = [
      held("sketch.png", 100),
      held("notes.md", 20, "text"),
      held("cfg.yaml", 9, "text"),
    ];
    const { taken, refused } = carryFiles(files, [held("sketch.png", 50)], NOW);
    // New task files with new ids; a name the task already holds is told apart.
    expect(taken.map((f) => [f.name, f.kind, f.size])).toEqual([
      ["sketch-2.png", "png", 100],
      ["notes.md", "text", 20],
    ]);
    expect(taken.every((f) => !files.some((g) => g.id === f.id))).toBe(true);
    expect(taken[0]?.preview).toBe("data:image/png;base64,AAAA");
    // The forge takes no YAML: named, not lost silently.
    expect(refused).toEqual([{ name: "cfg.yaml", reason: "unsupported_type" }]);

    const body = linkFiles("## Goal\n\nTrips\n", taken);
    const [image, text] = taken;
    expect(body).toBe(
      `## Goal\n\nTrips\n\n![sketch-2.png](${LINK_SCHEME}${image?.id ?? ""})\n[notes.md](${LINK_SCHEME}${text?.id ?? ""})`,
    );
    expect(linkFiles("x", [])).toBe("x");

    // Over the task's count the rest is refused.
    const many = Array.from({ length: MAX_FILES }, (_, i) => held(`${String(i)}.png`, 1));
    expect(carryFiles([held("one.png", 1)], many, NOW).refused).toEqual([
      { name: "one.png", reason: "too_many" },
    ]);
  });
});

describe("the demo interview (#2062)", () => {
  it("asks about files, ends with a draft and goes deeper on request", () => {
    const files = [{ name: "sketch.png", data: "AAAA" }];
    const first = demoInterviewRound("feature", "Dark mode", [], false, null, files);
    expect(first.questions[0]?.text).toContain("sketch.png");
    expect(first.questions).toHaveLength(3);
    const answered = (questions: typeof first.questions) =>
      questions.map((q) => ({ question: q.text, answer: "Yes" }));
    let turns = answered(first.questions);
    const second = demoInterviewRound("feature", "Dark mode", turns, false, null, files);
    expect(second.done).toBe(false);
    turns = [...turns, ...answered(second.questions)];
    const draft = demoInterviewRound("feature", "Dark mode", turns, false, null, files);
    expect(draft.done).toBe(true);
    expect(draft.description).toContain("## Open points");
    expect(draft.description).toContain("- sketch.png");

    const deeper = demoInterviewRound(
      "feature",
      "Dark mode",
      turns,
      false,
      draft.description,
      files,
    );
    expect(deeper.done).toBe(false);
    expect(deeper.questions[0]?.text).toContain("edge or error case");
    turns = [...turns, ...answered(deeper.questions), { question: "", answer: "Also print." }];
    const last = demoInterviewRound("feature", "Dark mode", turns, true, draft.description, files);
    expect(last.done).toBe(true);
    expect(last.description).toContain("## Notes\n\nAlso print.");
    expect(last.description).not.toContain("## Open points");
  });
});
