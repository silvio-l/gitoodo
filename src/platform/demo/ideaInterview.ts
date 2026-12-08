// The browser demo's stand-in for the interview of a new task (#2062). The demo has no AI, so a
// fixed set of questions per scope comes in two rounds, then a description built from the idea,
// the answers and the attached files in the sections the core asks the AI for. Going deeper after
// the description brings two more rounds about edge cases, scope, rollout and risks, then the
// revised description. An attached file the questions did not mention yet gets a question of its
// own. English, like the other demo texts.

import type {
  InterviewFile,
  InterviewQuestion,
  InterviewRound,
  InterviewScope,
  InterviewTurn,
} from "../../core/api";

const ask = (
  text: string,
  why: string,
  options: readonly string[] = [],
  recommended: number | null = null,
): InterviewQuestion => ({ text, why, options, recommended });

/** The rounds per scope, each question with the section its answer goes to. */
type Asked = readonly (readonly [InterviewQuestion, string])[];

const ROUNDS: Readonly<Record<InterviewScope, readonly Asked[]>> = {
  product: [
    [
      [
        ask(
          "What problem does it solve, and for whom?",
          "The idea names a solution, not the problem.",
        ),
        "Problem",
      ],
      [
        ask(
          "Which platform comes first?",
          "Platform decides the effort of the first version.",
          ["Web app", "Mobile app", "Desktop app"],
          0,
        ),
        "System and constraints",
      ],
    ],
    [
      [
        ask(
          "What must the first version do, and what can wait?",
          "Without a smallest scope the first version grows without end.",
        ),
        "First version",
      ],
      [ask("How will you see that it works?", "There is no success criterion yet."), "Success"],
    ],
  ],
  feature: [
    [
      [
        ask("What can't people do today that this changes?", "The goal is not stated yet."),
        "Background",
      ],
      [
        ask(
          "Who uses it?",
          "It decides where the feature lives.",
          ["Everyone", "Only admins", "Only new users"],
          0,
        ),
        "Behaviour",
      ],
    ],
    [
      [
        ask(
          "What must keep working as it does today?",
          "Changes to existing behaviour are a common gap.",
        ),
        "Fit with what exists",
      ],
      [
        ask(
          "When is it done? Name one thing you would check.",
          "There is no acceptance criterion yet.",
        ),
        "Acceptance criteria",
      ],
    ],
  ],
};

/** Going deeper after a description: the draft's open points first, then what is still thin. */
const DEEPER: readonly Asked[] = [
  [
    [
      ask(
        "Which edge or error case matters most?",
        "The draft lists edge cases as an open point.",
        ["No network", "Empty data", "Two people at once"],
        0,
      ),
      "Edge cases",
    ],
    [
      ask("What is explicitly out of scope?", "Without it the work grows unnoticed."),
      "Out of scope",
    ],
    [
      ask(
        "How should it roll out?",
        "Rollout is not settled yet.",
        ["For everyone at once", "Behind a setting first"],
        1,
      ),
      "Rollout",
    ],
  ],
  [[ask("Which risk worries you most?", "No risk is named yet."), "Risks"]],
];

const FILE_QUESTION = (name: string) =>
  ask(
    `What should the agent take from “${name}”?`,
    "Attached files are read along; say what matters in it.",
    ["Follow it closely", "Use it as inspiration"],
    0,
  );

/** The next round: the scope's questions in turn (going deeper, more of them), then the description. */
export function demoInterviewRound(
  scope: InterviewScope,
  idea: string,
  turns: readonly InterviewTurn[],
  finish: boolean,
  draft: string | null = null,
  files: readonly InterviewFile[] = [],
): InterviewRound {
  const asked = new Set(turns.map((turn) => turn.question));
  const rounds =
    draft === null || draft.trim() === "" ? ROUNDS[scope] : [...ROUNDS[scope], ...DEEPER];
  if (!finish) {
    const next = rounds.find((round) => round.some(([question]) => !asked.has(question.text)));
    const unasked = files
      .map((file) => FILE_QUESTION(file.name))
      .filter((question) => !asked.has(question.text));
    if (next !== undefined || unasked.length > 0) {
      const questions = [...unasked, ...(next ?? []).map(([question]) => question)].slice(0, 3);
      return { questions, done: false, description: "", imagesUnseen: false };
    }
  }
  return {
    questions: [],
    done: true,
    description: describe(scope, idea, turns, files, rounds),
    imagesUnseen: false,
  };
}

function describe(
  scope: InterviewScope,
  idea: string,
  turns: readonly InterviewTurn[],
  files: readonly InterviewFile[],
  rounds: readonly Asked[],
): string {
  const sections = new Map<string, string[]>();
  const put = (heading: string, line: string) => {
    sections.set(heading, [...(sections.get(heading) ?? []), line]);
  };
  const headings = new Map(rounds.flat().map(([question, heading]) => [question.text, heading]));
  for (const turn of turns) {
    const answer = turn.answer.trim();
    if (turn.question.trim() === "") {
      if (answer !== "") put("Notes", answer);
      continue;
    }
    const heading = headings.get(turn.question);
    const said = answer === "" ? "_Skipped: left to the agent._" : answer;
    if (heading !== undefined) put(heading, said);
  }
  for (const file of files) {
    const turn = turns.find((t) => t.question === FILE_QUESTION(file.name).text);
    const answer = turn?.answer.trim() ?? "";
    put("Attachments", answer === "" ? `- ${file.name}` : `- ${file.name}: ${answer}`);
  }
  const deeper = new Set(DEEPER.flat().map(([question]) => question.text));
  if (!turns.some((turn) => deeper.has(turn.question))) {
    put(
      "Open points",
      scope === "product"
        ? "- Edge and error cases, rollout and risks are not settled yet."
        : "- Edge and error cases, what is out of scope and the rollout are not settled yet.",
    );
  }
  const body = [...sections].map(([heading, lines]) => `## ${heading}\n\n${lines.join("\n\n")}`);
  return [`## Goal\n\n${idea.trim()}`, ...body].join("\n\n");
}
