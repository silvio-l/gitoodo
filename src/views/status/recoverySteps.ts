// The guided recovery of a worker computer whose desktop control does not work although Gitoodo
// checked and repaired it itself (`desktop_session` in the core): plain steps for the person at
// that computer, never a question from a worker.

import type { MessageKey } from "../../i18n";
import type { LastError } from "./model";

/** One step of the recovery, in order, with the computer's name where it says it. */
export interface RecoveryStep {
  readonly key: MessageKey;
  readonly host?: string;
}

/**
 * The steps for `error` (a `desktop_session` problem), in the order the person follows them;
 * a timed-out check is retried automatically. Only a confirmed session problem needs local action.
 */
export function recoverySteps(
  error: Pick<LastError, "problem" | "params">,
): readonly RecoveryStep[] {
  if (error.problem !== "desktop_session" || error.params?.permission !== "interactive_session")
    return [];
  const host = error.params.host ?? "";
  const go: RecoveryStep = { key: "health.recoveryGo", host };
  const check: RecoveryStep = { key: "health.recoveryCheck" };
  return [go, { key: "health.recoverySignIn" }, { key: "health.recoveryKeep" }, check];
}
