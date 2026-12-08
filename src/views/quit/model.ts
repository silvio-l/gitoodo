// Quit choice and background service states (#737): pure, so the texts and the offered actions are
// tested without the app. The decision whether to ask at all is made in the core
// (`service_control::quit_plan`), from the same states.

import type {
  ProcessState,
  QuitChoice,
  QuitRequest,
  ServiceName,
  ServiceProcess,
} from "../../core/api";
import type { MessageKey } from "../../i18n";
import { runStateOf, type RunState } from "../dashboard/control";

const STATE_TEXT: Readonly<Record<ProcessState, MessageKey>> = {
  running: "quit.stateRunning",
  restarting: "quit.stateRestarting",
  stopped: "quit.stateStopped",
  off: "quit.stateOff",
  not_installed: "quit.stateNotInstalled",
  unknown: "quit.stateUnknown",
};

const SERVICE_TEXT: Readonly<Record<ServiceName, MessageKey>> = {
  classifier: "health.componentClassifier",
  dispatcher: "health.componentDispatcher",
};

export function stateText(state: ProcessState): MessageKey {
  return STATE_TEXT[state];
}

export function serviceText(service: ServiceName): MessageKey {
  return SERVICE_TEXT[service];
}

/** Running, or about to be restarted by the service manager: works on while the app is gone. */
export function isActive(state: ProcessState): boolean {
  return state === "running" || state === "restarting";
}

/** Chip tone of a state: active calm, off and stopped as an outline, unknown as stale. */
export function stateTone(state: ProcessState): "selected" | "outline" | "stale" | "neutral" {
  if (state === "running") return "selected";
  if (state === "restarting" || state === "unknown") return "stale";
  if (state === "not_installed") return "neutral";
  return "outline";
}

/** The registered services; the not installed ones are no news in the dialog or the status. */
export function registered(services: readonly ServiceProcess[]): ServiceProcess[] {
  return services.filter((s) => s.state !== "not_installed");
}

/** Which switch the status window offers for the services as a whole. */
export function servicesAction(services: readonly ServiceProcess[]): "stop" | "start" | null {
  const present = registered(services);
  if (present.some((s) => isActive(s.state))) return "stop";
  if (present.some((s) => s.state === "stopped" || s.state === "off")) return "start";
  return null;
}

/**
 * The orchestrator's run state behind a quit request, read through the one run-state rule
 * (`runStateOf`, #735): the switch first, then whether the dispatcher process works on.
 */
export function quitRunState(request: QuitRequest): RunState {
  const dispatcher = request.services.find((s) => s.service === "dispatcher");
  return runStateOf({
    paused: request.paused,
    dispatcher: dispatcher !== undefined && isActive(dispatcher.state) ? "running" : "offline",
    modelError: false,
  });
}

/** What "keep running" means: with the switch off the services run but distribute nothing. */
export function keepText(request: QuitRequest): MessageKey {
  return quitRunState(request) === "paused" ? "quit.keepTextPaused" : "quit.keepText";
}

/**
 * Extra line of a service in the status window: a working dispatcher with the orchestrator
 * switched off runs but dispatches nothing (`runStateOf` reads "paused").
 */
export function serviceNote(process: ServiceProcess, paused: boolean): MessageKey | null {
  if (process.service !== "dispatcher" || !isActive(process.state)) return null;
  const state = runStateOf({ paused, dispatcher: "running", modelError: false });
  return state === "paused" ? "quit.dispatcherPaused" : null;
}

/** Order of the choices in the settings: ask first, it is the default. */
export const QUIT_CHOICES: readonly { readonly value: QuitChoice; readonly label: MessageKey }[] = [
  { value: "ask", label: "quit.choiceAsk" },
  { value: "keep_running", label: "quit.choiceKeep" },
  { value: "stop_all", label: "quit.choiceStop" },
];

/**
 * Name of a choice. The quit dialog's buttons and the setting's options read it from here, so a
 * choice remembered with "don't ask again" carries the same name in both places (#1049).
 */
export function choiceLabel(choice: QuitChoice): MessageKey {
  return QUIT_CHOICES.find((c) => c.value === choice)?.label ?? "quit.choiceAsk";
}

/** The message of a failed command (`CmdError.message`), else the error as text. */
export function errorMessage(err: unknown): string {
  if (typeof err === "object" && err !== null) {
    const { message } = err as { message?: unknown };
    if (typeof message === "string" && message !== "") return message;
  }
  return typeof err === "string" ? err : "";
}

/** The stored choice; anything unknown (an older or edited file) asks. */
export function storedChoice(value: string | undefined): QuitChoice {
  return QUIT_CHOICES.find((c) => c.value === value)?.value ?? "ask";
}
