// The status bar's worker count: how many workers of the autopilot run over all machines and how
// many places are free, from the dispatcher status the bar polls anyway (`useDispatcherStatus`).
// Its tooltip names each machine with its workers and places, and why nothing starts while places
// are free; a click opens the sessions.

import { sleepingHosts, type SleepWait } from "../../core/hostSleep";
import { sleepWaitLines } from "../status/hostWaitText";
import type { DispatcherStatusReply, MachinePlaces } from "../../core/types";
import { formatCount, t, tp } from "../../i18n";

/**
 * - `hidden`: direct mode, the status not read yet, or no dispatcher on this platform.
 * - `offline`: orchestrator mode without a running dispatcher.
 * - `stopped`: the autopilot starts nothing (everything stopped, or no repo has it on); `running`
 *   workers still finish.
 * - `counting`: `running` of `places` (the machines that take work, at most `max_workers`),
 *   `free` of them free.
 */
export type WorkerCount =
  | { readonly kind: "hidden" }
  | { readonly kind: "offline" }
  | {
      readonly kind: "stopped";
      readonly reason: "halted" | "no_autopilot";
      readonly running: number;
      readonly machines: readonly MachinePlaces[];
      readonly asleep: readonly SleepWait[];
    }
  | {
      readonly kind: "counting";
      readonly running: number;
      readonly places: number;
      readonly free: number;
      readonly machines: readonly MachinePlaces[];
      readonly asleep: readonly SleepWait[];
      /** The total limit, when it is below what the machines offer together. */
      readonly capped: number | null;
      /** Ready issues no machine can take under their labels. */
      readonly hostWaits: number;
    };

/** A machine that answers and takes new workers. */
function takesWork(machine: MachinePlaces): boolean {
  return machine.online && machine.paused !== true;
}

const sum = (values: readonly number[]) => values.reduce((total, value) => total + value, 0);

/**
 * The count from the dispatcher's reply. `halted` is the app's own copy of the emergency stop,
 * quicker than the dispatcher's next round. An older dispatcher without the machines gives its
 * total limit and its own count.
 */
export function workerCount(
  reply: DispatcherStatusReply | null,
  orchestrator: boolean,
  halted: boolean,
): WorkerCount {
  if (!orchestrator || reply === null || reply.state === "unsupported") return { kind: "hidden" };
  if (reply.state === "offline") return { kind: "offline" };
  const status = reply.status;
  if (status === null) return { kind: "hidden" };
  const asleep = sleepingHosts(status.host_sleep);
  const machines = (status.places ?? []).filter(
    (machine) => !asleep.some(({ host }) => host === machine.name),
  );
  const known = (status.places?.length ?? 0) > 0;
  // Offline machines are unreachable and carry stale counts not shown on the Sessions page.
  const online = machines.filter((m) => m.online);
  const running = known ? sum(online.map((m) => m.running)) : status.workers;
  const stopped = halted ? "halted" : status.stopped;
  if (stopped !== undefined) return { kind: "stopped", reason: stopped, running, machines, asleep };
  const max = Math.max(status.max_workers, 0);
  const open = online.filter(takesWork);
  const offered = known ? sum(open.map((m) => m.places)) : max;
  const machineFree = known
    ? sum(open.map((m) => Math.max(m.places - m.running, 0)))
    : Math.max(max - running, 0);
  const free = Math.max(Math.min(machineFree, max - running), 0);
  const places = Math.min(offered, max);
  return {
    kind: "counting",
    running,
    places,
    free,
    machines,
    asleep,
    capped: known && offered > max ? max : null,
    hostWaits: status.host_waits ?? 0,
  };
}

/** One machine in the tooltip: "macstudio 2/3", or why it takes no new worker. */
function machineText(machine: MachinePlaces): string {
  const values = {
    name: machine.name,
    running: formatCount(machine.running),
    places: formatCount(machine.places),
  };
  if (!machine.online) return t("workerBar.machineOffline", values);
  return t(machine.paused === true ? "workerBar.machinePaused" : "workerBar.machine", values);
}

/**
 * What the entry says: `lead` always shows, `rest` only where the bar has room (a narrow bar keeps
 * it for screen readers); `title` is the tooltip. `waits` are the lines on why nothing starts
 * although places are free (the agents' usage gates), said only while places are free.
 */
export function workerCountTexts(
  count: WorkerCount,
  waits: readonly string[] = [],
): { readonly lead: string; readonly rest: string | null; readonly title: string } | null {
  switch (count.kind) {
    case "hidden":
      return null;
    case "offline":
      return {
        lead: t("workerBar.offline"),
        rest: null,
        title: `${t("workerBar.offline")}\n${t("workers.offline")}`,
      };
    case "stopped": {
      const lead = t(count.reason === "halted" ? "workerBar.halted" : "workerBar.paused");
      const rest = count.running > 0 ? tp("workerBar.windDown", count.running) : null;
      const lines = [
        rest === null ? lead : `${lead} · ${rest}`,
        ...machineLine(count.machines),
        ...sleepWaitLines(count.asleep),
        count.reason === "halted" ? t("halt.bannerText") : t("workerBar.pausedHint"),
        t("workerBar.open"),
      ];
      return { lead, rest, title: lines.join("\n") };
    }
    case "counting": {
      const values = { running: formatCount(count.running), places: formatCount(count.places) };
      let lead: string;
      let rest: string | null;
      if (count.running === 0) {
        lead = count.free > 0 ? t("workerBar.idle") : t("workerBar.noPlace");
        rest = count.free > 0 ? tp("workerBar.free", count.free) : null;
      } else {
        lead = t("workerBar.lead", values);
        rest = count.free > 0 ? tp("workerBar.free", count.free) : t("workerBar.full");
      }
      const lines = [
        rest === null ? lead : `${lead} · ${rest}`,
        ...machineLine(count.machines),
        ...sleepWaitLines(count.asleep),
        ...(count.capped === null
          ? []
          : [t("workerBar.capped", { max: formatCount(count.capped) })]),
        ...(count.free > 0 ? waits : []),
        ...(count.hostWaits > 0 ? [tp("workerBar.hostWaits", count.hostWaits)] : []),
        t("workerBar.open"),
      ];
      return { lead, rest, title: lines.join("\n") };
    }
  }
}

function machineLine(machines: readonly MachinePlaces[]): string[] {
  return machines.length === 0 ? [] : [machines.map(machineText).join(" · ")];
}
