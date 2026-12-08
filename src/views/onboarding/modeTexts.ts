import type { AppMode } from "../../core/types";
import type { MessageKey } from "../../i18n";

// Direct mode skips the orchestrator steps (model.ts `shows`): its texts announce no work-repo
// choice and speak of no workers (#1373).

/** Text of the repos step: none connected, or what reading a repo leads to in this mode. */
export function reposTextKey(mode: AppMode, accounts: number): MessageKey {
  if (accounts === 0) return "onboarding.reposNone";
  return mode === "direct" ? "onboarding.reposTextDirect" : "onboarding.reposText";
}

/** Text and side panel text of the notifications step. */
export function notifyTextKeys(mode: AppMode): {
  readonly text: MessageKey;
  readonly panel: MessageKey;
} {
  return mode === "direct"
    ? { text: "onboarding.notifyTextDirect", panel: "onboarding.panelNotifyTextDirect" }
    : { text: "onboarding.notifyText", panel: "onboarding.panelNotifyText" };
}
