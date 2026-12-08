import { describe, expect, it } from "vitest";
import type { InterviewQuestion, InterviewRound, InterviewTurn } from "../../core/api";
import {
  CHECK_QUESTIONS,
  MAX_QUESTIONS,
  START,
  afterAnswers,
  answerText,
  applyInterview,
  asked,
  canGoDeeper,
  nextTurns,
  sheetStep,
  startAnswer,
  withAddition,
} from "./interviewModel";

const PICK: InterviewQuestion = {
  text: "Which platform comes first?",
  why: "Platform decides the effort.",
  options: ["Web app", "Mobile app"],
  recommended: 1,
};
const OPEN: InterviewQuestion = { text: "Who uses it?", why: "", options: [], recommended: null };

describe("idea interview (#2062)", () => {
  it("starts with the recommendation picked, only when it is one of the options", () => {
    expect(startAnswer(PICK)).toEqual({ choice: 1, text: "" });
    expect(startAnswer(OPEN)).toEqual({ choice: null, text: "" });
    expect(startAnswer({ ...PICK, recommended: 5 })).toEqual({ choice: null, text: "" });
  });

  it("turns answers into turns: own words win, else the option, else a skip", () => {
    const turns = nextTurns(
      [{ question: "Earlier?", answer: "Yes" }],
      [PICK, OPEN, PICK],
      [{ choice: 0, text: "  " }, { choice: null, text: " Admins " }, undefined],
    );
    expect(turns).toEqual([
      { question: "Earlier?", answer: "Yes" },
      { question: PICK.text, answer: "Web app" },
      { question: OPEN.text, answer: "Admins" },
      { question: PICK.text, answer: "" },
    ]);
    expect(answerText(PICK, { choice: 1, text: "Both" })).toBe("Both");
  });

  it("puts the description in place of the idea and keeps other text above it", () => {
    expect(applyInterview("", "idea", "## Goal\n\nX\n")).toBe("## Goal\n\nX");
    expect(applyInterview(" idea \n", "idea", "## Goal")).toBe("## Goal");
    expect(applyInterview("Notes", "idea", "## Goal")).toBe("Notes\n\n## Goal");
  });
});

const round = (questions: readonly InterviewQuestion[]): InterviewRound => ({
  questions,
  done: false,
  description: "",
  imagesUnseen: false,
});
const described = (description: string, imagesUnseen = false): InterviewRound => ({
  questions: [],
  done: true,
  description,
  imagesUnseen,
});
const turnsOf = (n: number): InterviewTurn[] =>
  Array.from({ length: n }, (_, i) => ({ question: `Q${String(i)}?`, answer: "A" }));

describe("the person decides when the interview ends (#2062)", () => {
  it("shows a description the AI wrote on its own as a draft to go deeper on", () => {
    let sheet = sheetStep(START, { type: "send", turns: [], finish: false });
    expect(sheet.phase).toEqual({ kind: "busy", finish: false });
    sheet = sheetStep(sheet, { type: "round", round: round([PICK, OPEN]) });
    expect(sheet.rounds).toBe(1);
    expect(sheet.phase.kind).toBe("asking");
    sheet = sheetStep(sheet, { type: "answer", at: 1, change: { text: "Families" } });
    if (sheet.phase.kind !== "asking") throw new Error("asking");
    const next = afterAnswers(sheet, sheet.phase.questions, sheet.phase.answers);
    expect(next.check).toBe(false);
    sheet = sheetStep(sheet, { type: "send", turns: next.turns, finish: false });
    // The AI had enough after one round: done, but not over.
    sheet = sheetStep(sheet, { type: "round", round: described("## Goal\n\nTrips") });
    expect(sheet.phase).toEqual({
      kind: "review",
      description: "## Goal\n\nTrips",
      stopped: "ai",
      addition: "",
    });
    expect(canGoDeeper(sheet)).toBe(true);

    // The person edits the draft and adds something; "Go deeper" sends both.
    sheet = sheetStep(sheet, { type: "edit", description: "## Goal\n\nTrips for families" });
    sheet = sheetStep(sheet, { type: "addition", text: "  Also offline. " });
    expect(sheet.draft).toBe("## Goal\n\nTrips for families");
    if (sheet.phase.kind !== "review") throw new Error("review");
    const deeper = withAddition(sheet.turns, sheet.phase.addition);
    expect(deeper.at(-1)).toEqual({ question: "", answer: "Also offline." });
    expect(asked(deeper)).toBe(2);
    sheet = sheetStep(sheet, { type: "send", turns: deeper, finish: false });
    sheet = sheetStep(sheet, { type: "round", round: round([OPEN]) });
    expect(sheet.rounds).toBe(2);
    expect(sheet.phase.kind).toBe("asking");
    // The draft stays for the rounds that revise it.
    expect(sheet.draft).toBe("## Goal\n\nTrips for families");

    // "Summarise now" names the person as the one who stopped.
    sheet = sheetStep(sheet, { type: "send", turns: deeper, finish: true });
    sheet = sheetStep(sheet, { type: "round", round: described("## Goal\n\nv2", true) });
    expect(sheet.phase).toMatchObject({ kind: "review", stopped: "person" });
    expect(sheet.imagesUnseen).toBe(true);
    expect(withAddition(deeper, "  ")).toEqual(deeper);
  });

  it("asks every 15 questions instead of ending, and stops only at the technical bound", () => {
    const sheet = { ...START, turns: turnsOf(CHECK_QUESTIONS - 2), rounds: 5 };
    const three = afterAnswers(sheet, [PICK, OPEN, OPEN], []);
    expect(asked(three.turns)).toBe(CHECK_QUESTIONS + 1);
    expect(three.check).toBe(true);
    const checked = sheetStep(sheet, { type: "check", turns: three.turns });
    expect(checked.phase).toEqual({ kind: "check" });
    expect(checked.turns).toHaveLength(CHECK_QUESTIONS + 1);
    // Within the same fifteen no second check.
    expect(afterAnswers(checked, [PICK], []).check).toBe(false);
    // Additions are no questions.
    expect(asked([...turnsOf(3), { question: " ", answer: "x" }])).toBe(3);

    // At the bound the AI must write; the description cannot be taken deeper.
    const full = { ...START, turns: turnsOf(MAX_QUESTIONS - 1) };
    expect(afterAnswers(full, [PICK], []).check).toBe(false);
    let last = sheetStep(full, { type: "send", turns: turnsOf(MAX_QUESTIONS), finish: false });
    last = sheetStep(last, { type: "round", round: described("## Goal") });
    expect(last.phase).toMatchObject({ kind: "review", stopped: "limit" });
    expect(canGoDeeper(last)).toBe(false);
  });

  it("keeps the request for a retry and ignores rounds out of place", () => {
    let sheet = sheetStep(START, { type: "send", turns: turnsOf(2), finish: true });
    sheet = sheetStep(sheet, { type: "round", round: null });
    expect(sheet.phase).toEqual({ kind: "failed", finish: true });
    expect(sheet.turns).toHaveLength(2);
    expect(sheetStep(sheet, { type: "round", round: described("x") })).toBe(sheet);
    expect(sheetStep(START, { type: "edit", description: "x" })).toBe(START);
  });
});
