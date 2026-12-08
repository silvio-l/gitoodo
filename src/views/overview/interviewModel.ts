// The interview's bookkeeping (#2062), apart from the view: what an answer to a question is,
// the answered turns sent with the next round, the sheet's steps (asking, the soft limit, the
// description and going deeper after it) and how the description goes into the task's
// description field. The person decides when it ends: a description the AI writes on its own is
// a draft to go deeper on, and the soft limit only asks.

import type { InterviewQuestion, InterviewRound, InterviewTurn } from "../../core/api";

/** What the person gave for one question: a picked option and/or own words. */
export interface InterviewAnswer {
  readonly choice: number | null;
  readonly text: string;
}

/** The answer a question starts with: the AI's recommendation picked, nothing typed. */
export function startAnswer(question: InterviewQuestion): InterviewAnswer {
  const choice = question.recommended;
  return {
    choice: choice !== null && choice >= 0 && choice < question.options.length ? choice : null,
    text: "",
  };
}

/** The answer as text: own words win, else the picked option; empty is a skip. */
export function answerText(
  question: InterviewQuestion,
  answer: InterviewAnswer | undefined,
): string {
  const own = answer?.text.trim() ?? "";
  if (own !== "") return own;
  const choice = answer?.choice ?? null;
  return choice === null ? "" : (question.options[choice] ?? "").trim();
}

/** The turns so far plus this round's questions with their answers. */
export function nextTurns(
  turns: readonly InterviewTurn[],
  questions: readonly InterviewQuestion[],
  answers: readonly (InterviewAnswer | undefined)[],
): InterviewTurn[] {
  return [
    ...turns,
    ...questions.map((question, i) => ({
      question: question.text,
      answer: answerText(question, answers[i]),
    })),
  ];
}

/**
 * The description field after "Use description": the interview's description replaces the idea
 * it started from (it is written from it); anything else typed there is kept above it.
 */
export function applyInterview(body: string, idea: string, description: string): string {
  const kept = body.trim();
  const result = description.trim();
  if (kept === "" || kept === idea.trim()) return result;
  return `${kept}\n\n${result}`;
}

/** After every this many questions the sheet asks whether to go on (`CHECK_QUESTIONS`). */
export const CHECK_QUESTIONS = 15;
/** The technical bound (`MAX_QUESTIONS` in the core): there the AI must write the description. */
export const MAX_QUESTIONS = 60;

/** Questions asked in `turns`; what the person added is no question. */
export function asked(turns: readonly InterviewTurn[]): number {
  return turns.filter((turn) => turn.question.trim() !== "").length;
}

/** `turns` with what the person added in their own words, when they added something. */
export function withAddition(turns: readonly InterviewTurn[], text: string): InterviewTurn[] {
  const added = text.trim();
  return added === "" ? [...turns] : [...turns, { question: "", answer: added }];
}

/** Why the description is there: the AI had enough, the person asked, or the technical bound. */
export type Stopped = "ai" | "person" | "limit";

/** Where the sheet is. */
export type Phase =
  | { readonly kind: "start" }
  | { readonly kind: "busy"; readonly finish: boolean }
  | {
      readonly kind: "asking";
      readonly questions: readonly InterviewQuestion[];
      readonly answers: readonly InterviewAnswer[];
    }
  /** The soft limit: every `CHECK_QUESTIONS` questions the person says whether to go on. */
  | { readonly kind: "check" }
  | {
      readonly kind: "review";
      readonly description: string;
      readonly stopped: Stopped;
      /** "Add something": goes in as a turn of its own when the person goes deeper. */
      readonly addition: string;
    }
  | { readonly kind: "failed"; readonly finish: boolean };

/** The whole interview as the sheet keeps it. */
export interface Sheet {
  /** What the next (or the running) round is sent with. */
  readonly turns: readonly InterviewTurn[];
  /** The latest description, which a deeper round revises; "" before the first. */
  readonly draft: string;
  /** Rounds of questions so far. */
  readonly rounds: number;
  /** The last round's agent saw only the images' names. */
  readonly imagesUnseen: boolean;
  readonly phase: Phase;
}

export const START: Sheet = {
  turns: [],
  draft: "",
  rounds: 0,
  imagesUnseen: false,
  phase: { kind: "start" },
};

export type SheetEvent =
  /** A round goes out with `turns` (and the draft); `finish` asks for the description. */
  | { readonly type: "send"; readonly turns: readonly InterviewTurn[]; readonly finish: boolean }
  /** A round came back (`null`: no usable answer). */
  | { readonly type: "round"; readonly round: InterviewRound | null }
  /** This round's answers are in and reach the soft limit: ask before the next round. */
  | { readonly type: "check"; readonly turns: readonly InterviewTurn[] }
  | { readonly type: "answer"; readonly at: number; readonly change: Partial<InterviewAnswer> }
  | { readonly type: "edit"; readonly description: string }
  | { readonly type: "addition"; readonly text: string };

/** The sheet after `event`. */
export function sheetStep(sheet: Sheet, event: SheetEvent): Sheet {
  const phase = sheet.phase;
  switch (event.type) {
    case "send":
      return { ...sheet, turns: event.turns, phase: { kind: "busy", finish: event.finish } };
    case "check":
      return { ...sheet, turns: event.turns, phase: { kind: "check" } };
    case "round": {
      if (phase.kind !== "busy") return sheet;
      const round = event.round;
      if (round === null) return { ...sheet, phase: { kind: "failed", finish: phase.finish } };
      const imagesUnseen = round.imagesUnseen;
      if (round.done) {
        const stopped: Stopped = phase.finish
          ? "person"
          : asked(sheet.turns) >= MAX_QUESTIONS
            ? "limit"
            : "ai";
        return {
          ...sheet,
          imagesUnseen,
          draft: round.description,
          phase: { kind: "review", description: round.description, stopped, addition: "" },
        };
      }
      return {
        ...sheet,
        imagesUnseen,
        rounds: sheet.rounds + 1,
        phase: {
          kind: "asking",
          questions: round.questions,
          answers: round.questions.map(startAnswer),
        },
      };
    }
    case "answer":
      if (phase.kind !== "asking") return sheet;
      return {
        ...sheet,
        phase: {
          ...phase,
          answers: phase.answers.map((a, i) => (i === event.at ? { ...a, ...event.change } : a)),
        },
      };
    case "edit":
      if (phase.kind !== "review") return sheet;
      // The edited description is the draft a deeper round revises.
      return {
        ...sheet,
        draft: event.description,
        phase: { ...phase, description: event.description },
      };
    case "addition":
      if (phase.kind !== "review") return sheet;
      return { ...sheet, phase: { ...phase, addition: event.text } };
  }
}

/**
 * What "Next" does with this round's answers: the turns to send, and whether the soft limit is
 * reached first (every `CHECK_QUESTIONS` questions, below the technical bound).
 */
export function afterAnswers(
  sheet: Sheet,
  questions: readonly InterviewQuestion[],
  answers: readonly (InterviewAnswer | undefined)[],
): { readonly turns: InterviewTurn[]; readonly check: boolean } {
  const turns = nextTurns(sheet.turns, questions, answers);
  const before = Math.floor(asked(sheet.turns) / CHECK_QUESTIONS);
  const after = asked(turns);
  return {
    turns,
    check: Math.floor(after / CHECK_QUESTIONS) > before && after < MAX_QUESTIONS,
  };
}

/** Whether the person can still go deeper: below the technical bound. */
export function canGoDeeper(sheet: Sheet): boolean {
  return asked(sheet.turns) < MAX_QUESTIONS;
}
