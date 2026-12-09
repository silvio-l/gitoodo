import type { HostSleep } from "./types";

export type SleepState = "sleeping" | "waking";

export interface SleepWait {
  readonly host: string | null;
  readonly state: SleepState;
}

export function sleepState(sleep: HostSleep | undefined): SleepState | undefined {
  return sleep?.waking === true ? "waking" : sleep?.sleeping === true ? "sleeping" : undefined;
}

export function sleepingHosts(fleet: Readonly<Record<string, HostSleep>> | undefined) {
  return Object.entries(fleet ?? {}).flatMap(([host, sleep]) => {
    const state = sleepState(sleep);
    return state === undefined ? [] : [{ host, state }];
  });
}
