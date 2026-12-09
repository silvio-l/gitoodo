// The words of the status page (#519, #924) that the page in the window and its short form on
// the phone (#2115, `phoneStatus.ts`) share: a part's state and line name, its note, the sentence
// at the top and the button of the step that fixes a problem.

import { sleepWaitLines } from "./hostWaitText";
import { formatDateTime, formatList, t, tp, type MessageKey } from "../../i18n";
import type { FixAction, HealthState, Note } from "./model";
import type { RowId, Summary } from "./page";
import { stepActivityText } from "./partTexts";

export const STATE_TEXT: Record<HealthState, MessageKey> = {
  running: "health.stateRunning",
  needs_you: "health.stateNeedsYou",
  idle: "health.stateIdle",
  stopped: "health.stateStopped",
  off: "health.stateOff",
  error: "health.stateError",
};

export const ROW_NAMES: Record<RowId, MessageKey> = {
  app_sync: "health.componentAppSync",
  dispatcher: "health.componentDispatcher",
  workers: "health.componentWorkers",
  triage: "health.componentTriage",
  resolver: "health.componentResolver",
  services: "quit.servicesTitle",
  keychain: "health.componentKeychain",
};

/** The button of the step that fixes a problem. */
export const ACTION_TEXT: Record<FixAction["kind"], MessageKey> = {
  grant_keychain: "health.actionGrantKeychain",
  sign_in: "health.actionSignIn",
  claude_login: "services.loginAction",
  restart_service: "health.actionRestart",
  start_service: "health.actionStartClassifier",
  install_service: "doctor.fixInstallService",
  open_settings: "health.actionSettings",
  open_hosts: "health.actionHosts",
  clean_up: "hygiene.cleanUp",
  open_storage: "storage.diskOpen",
  open_login_items: "setup.loginItemsOpen",
  request_desktop_permission: "health.actionRequestPermission",
  recheck_desktop: "health.actionRecheck",
  open_triage: "health.actionTriageLimit",
};

/** Why a part does not run although nothing is broken. */
export function noteText(note: Note): string {
  switch (note.kind) {
    case "sleep_wait":
      return sleepWaitLines(note.waits).join(" ");
    case "machine_wait":
      return tp("health.noteMachineWait", note.count);
    case "usage_limit":
      return note.until === null
        ? t("health.noteUsageLimit")
        : t("health.noteUsageLimitUntil", { time: formatDateTime(note.until) });
    case "paused":
      return t("health.notePaused");
    case "build_cleaning":
      return tp("health.noteBuildCleaning", note.count);
    case "disk_low":
      return t(note.cleaning === true ? "hygiene.diskCleaningWorkers" : "hygiene.diskLowWorkers");
    case "services_wait":
      return t("health.noteServicesWait");
    case "step_activity":
      return stepActivityText(note, Date.now());
  }
}

export function summaryText(summary: Summary): string {
  switch (summary.kind) {
    case "ok":
      return t("shell.overallOk");
    case "halted":
      return t("shell.overallHalted");
    case "needs":
      return tp("shell.overallNeeds", summary.count);
    case "stopped":
      return t("health.summaryStopped", {
        parts: formatList(summary.rows.map((id) => t(ROW_NAMES[id]))),
      });
  }
}
