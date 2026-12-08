import type { SelfUpdateState, UpdatePhase, UpdateRefusal } from "../../core/api";
import type { Settings } from "../../core/types";
import type { MessageKey } from "../../i18n";

/** Text of a refused or failed in-app update (#1569); each one says that nothing changed. */
export function refusalKey(reason: UpdateRefusal): MessageKey {
  return `selfUpdate.${reason}`;
}

/** Whether an attempt runs, so the window looks again soon and offers no second start. */
export function phaseBusy(phase: UpdatePhase): boolean {
  return phase.kind === "preparing" || phase.kind === "installing";
}

/** The line About shows for a phase, or `null` while nothing happens. */
export function phaseLine(phase: UpdatePhase): { key: MessageKey; version?: string } | null {
  switch (phase.kind) {
    case "idle":
      return null;
    case "preparing":
      return phase.version === ""
        ? { key: "settings.updateChecking" }
        : { key: "selfUpdate.preparing", version: phase.version };
    case "installing":
      return { key: "selfUpdate.installing", version: phase.version };
    case "ready":
      return { key: "selfUpdate.ready", version: phase.version };
    case "failed":
      return { key: refusalKey(phase.reason) };
  }
}

/**
 * What the notice above the list shows: the one-time explanation of the automatic update where the
 * app can update itself and the person has not closed it yet, else a prepared update waiting for
 * the restart, else nothing.
 */
export function noticeOf(
  state: SelfUpdateState | null,
  settings: Settings | null,
): { kind: "explain" } | { kind: "ready"; version: string } | null {
  if (state === null || !state.supported || settings === null) return null;
  if (settings.auto_update_explained !== true) return { kind: "explain" };
  if (state.phase.kind === "ready") return { kind: "ready", version: state.phase.version };
  return null;
}
