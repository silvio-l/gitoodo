import type { SyncedList } from "./client";
import { VERSION, capabilitiesOf } from "./protocol";

export function repositoryVersion(sync: SyncedList): string | null {
  return capabilitiesOf(sync, VERSION).includes("orchestrator")
    ? (sync.orchestrator ?? null)
    : null;
}

export interface Repository {
  readonly account: string;
  readonly repo: string;
  readonly state: "active" | "paused" | "observed";
  readonly autopilot: boolean;
  readonly running: number;
}

export function pilotLabel(repo: Repository) {
  if (repo.autopilot) return "pilotOn";
  return repo.state === "observed" ? "pilotObserved" : "pilotPaused";
}
