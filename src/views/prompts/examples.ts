// A few starting prompts for an empty library (#1820), with English instructions: what people ask
// coding agents for most (review, tests first, a plan, a bug's cause, a pull request text).

import { promptAddAll, type Added } from "../../core/promptsApi";
import { LIBRARY_PROMPTS } from "../../core/builtinPrompts";
import { t, type MessageKey } from "../../i18n";
import { setPrompts } from "./promptStore";

const EXAMPLES: readonly (readonly [MessageKey, keyof typeof LIBRARY_PROMPTS, MessageKey])[] = [
  ["prompts.exReviewTitle", "exReviewText", "prompts.exReviewTag"],
  ["prompts.exTestsTitle", "exTestsText", "prompts.exTestsTag"],
  ["prompts.exPlanTitle", "exPlanText", "prompts.exPlanTag"],
  ["prompts.exBugTitle", "exBugText", "prompts.exBugTag"],
  ["prompts.exPullTitle", "exPullText", "prompts.exPullTag"],
];

/** Adds the examples (those whose text the library holds already stay out). */
export function addExamples(): Promise<Added> {
  const drafts = EXAMPLES.map(([title, text, tag]) => ({
    title: t(title),
    text: LIBRARY_PROMPTS[text],
    tags: [t(tag)],
  }));
  return promptAddAll(drafts).then((reply) => {
    setPrompts(reply.prompts);
    return reply.added;
  });
}
