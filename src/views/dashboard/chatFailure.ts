// The orchestrator chat's error bar text (#338): the real cause with the agent's name, the program
// it tried to start and the command that fixes it, so the bar never sends the user to a settings
// page that calls the agent ready.

import { AGENT_NAME } from "../../core/aiModels";
import { t, type MessageKey } from "../../i18n";
import type { ChatFailure, ChatState } from "./chat";

const FAILURE_TEXT: Readonly<Record<ChatFailure, MessageKey>> = {
  cli_missing: "dashboard.chatCliMissing",
  agent_not_installed: "dashboard.chatAgentNotInstalled",
  agent_not_logged_in: "dashboard.chatAgentNotLoggedIn",
  chat_start_failed: "dashboard.chatStartFailed",
  chat_not_running: "dashboard.chatNotRunning",
  chat_send_failed: "dashboard.chatSendFailed",
  unknown: "dashboard.chatUnknown",
};

/** The failures that name their agent, with the text that says what is wrong with it. */
const AGENT_FAILURE_TEXT: Partial<Readonly<Record<ChatFailure, MessageKey>>> = {
  agent_not_installed: "dashboard.chatAgentMissing",
  agent_not_logged_in: "dashboard.chatAgentLogin",
  chat_start_failed: "dashboard.chatAgentStart",
};

/** The error bar's text for the chat's last failure; empty when there is none. */
export function failureText(state: Pick<ChatState, "failure" | "failureAgent">): string {
  const { failure, failureAgent } = state;
  if (failure === null) return "";
  const named = AGENT_FAILURE_TEXT[failure];
  if (named === undefined || failureAgent === null) return t(FAILURE_TEXT[failure]);
  const name = AGENT_NAME[failureAgent.agent];
  const text = t(named, { agent: name, program: failureAgent.program ?? name });
  return failureAgent.fix === null ? text : `${text} ${failureAgent.fix}`;
}

/** Whether the log holds more about the failure than the bar says (a start that failed). */
export function failureHasLog(failure: ChatFailure): boolean {
  return (
    failure !== "cli_missing" &&
    failure !== "agent_not_installed" &&
    failure !== "agent_not_logged_in"
  );
}
