// "Open terminal" on a question (#1645): the commands a question's options name in backticks,
// offered to stand in the prompt of the person's shell. Pure, tested without a DOM.

import type { QuestionBlock } from "../../question/types";

/** The longest command offered, in characters (the core types at most this many). */
const MAX_COMMAND = 1000;

/** The spans in single backticks of `text`, in order; a span over two lines is no command. */
function spans(text: string): string[] {
  const found: string[] = [];
  for (const match of text.matchAll(/`([^`\n]+)`/g)) {
    const command = (match[1] ?? "").trim();
    if (command !== "" && command.length <= MAX_COMMAND) found.push(command);
  }
  return found;
}

/**
 * The commands in backticks of the options (labels and consequences) of `block`, each once, in
 * the order they appear. Empty without a block or without any.
 */
export function optionCommands(block: QuestionBlock | undefined): readonly string[] {
  if (block === undefined) return [];
  const seen = new Set<string>();
  for (const question of block.questions) {
    if (question.kind !== "single" && question.kind !== "multiple") continue;
    for (const option of question.options) {
      for (const command of [...spans(option.label), ...spans(option.consequence ?? "")]) {
        seen.add(command);
      }
    }
  }
  return [...seen];
}
