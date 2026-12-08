// Texts of the chat's own slash commands (#432), shared by the composer and the help center, so
// both describe each command with the same words.

import type { MessageKey } from "../../i18n";
import type { ArgKind } from "./triggers";

/** Description per command of `COMMANDS`; a command without one fails `topics.test.ts`. */
export const COMMAND_TEXT: Readonly<Record<string, MessageKey>> = {
  status: "chatTriggers.cmdStatus",
  doctor: "chatTriggers.cmdDoctor",
  release: "chatTriggers.cmdRelease",
  questions: "chatTriggers.cmdQuestions",
  pause: "chatTriggers.cmdPause",
  resume: "chatTriggers.cmdResume",
  context: "chatTriggers.cmdContext",
  model: "chatTriggers.cmdModel",
  help: "chatTriggers.cmdHelp",
};

export const ARG_TEXT: Readonly<Record<ArgKind, MessageKey>> = {
  target: "chatTriggers.argTarget",
  milestone: "chatTriggers.argMilestone",
  repo: "chatTriggers.argRepo",
  scope: "chatTriggers.argScope",
};
