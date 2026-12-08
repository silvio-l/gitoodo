// State of one background service for settings and status (#529): running, stopped, failing or
// outdated (the installed service binary differs from the app's). Pure, so the mapping is tested
// without the app.

import type { ServiceName, SetupStatus } from "../../core/api";

export type ServiceState = "not_installed" | "running" | "stopped" | "failing" | "outdated";

export type ServiceControl = "start" | "stop" | "restart";

/** Which buttons a state offers: a hung or failing service is restarted, never only started. */
export function controlsFor(state: ServiceState): readonly ServiceControl[] {
  switch (state) {
    case "not_installed":
      return [];
    case "stopped":
      return ["start"];
    case "running":
      return ["restart", "stop"];
    case "failing":
    case "outdated":
      return ["restart", "stop"];
  }
}

/** The state of `service` from the setup checks. */
export function serviceState(status: SetupStatus, service: ServiceName): ServiceState {
  const registered =
    (service === "classifier" ? status.service : status.dispatcher_service) === "installed";
  if (!registered) return "not_installed";
  if (status.version_state === "mismatch") return "outdated";
  if (service === "classifier") {
    const live = status.classifier;
    if (live === null) return "stopped";
    return live.errors.length > 0 || live.approvals_needed.length > 0 ? "failing" : "running";
  }
  return status.dispatcher_running ? "running" : "stopped";
}
