// What ready issues wait for at the worker machines and why, in words (#750, #1643): one line
// for places with room for one, every reason for the status line and the help.

import type { SleepWait } from "../../core/hostSleep";
import { t, tp } from "../../i18n";
import { OFFLINE_BY_CAUSE, userWaitCount, type HostWaitSummary } from "../dashboard/control";

const PLATFORM_KEYS = {
  macos: "health.hostWaitNeedsMac",
  windows: "health.hostWaitNeedsWindows",
  linux: "health.hostWaitNeedsLinux",
} as const;

/**
 * Issues waiting for a system no worker machine runs, in one calm sentence: "12 issues need a
 * Windows machine, 42 issues need a Linux machine. They start once one is connected."
 */
export function platformLine(platforms: HostWaitSummary["platforms"]): string {
  const list = platforms
    .map(({ platform, count }) =>
      platform in PLATFORM_KEYS
        ? tp(PLATFORM_KEYS[platform as keyof typeof PLATFORM_KEYS], count)
        : tp("health.hostWaitNeedsOther", count, { platform }),
    )
    .join(t("health.hostWaitPlatformJoin"));
  return t("health.hostWaitPlatformLine", { list });
}

const machineList = (machines: readonly string[]): string =>
  machines.join(t("health.hostWaitPlatformJoin"));

/**
 * The waits other than unknown `host:` names, one sentence per reason, the machine named where
 * the dispatcher names it (#1643): one that does not answer, one whose disk is nearly full, one
 * whose build budget has no room for the issue's build (#1804), a
 * label contradiction, a missing agent, and waits an older dispatcher counted without a reason.
 */
export function hostWaitReasonLines(summary: HostWaitSummary): string[] {
  const lines: string[] = [];
  if (summary.offline > 0) {
    // Exactly one machine offline with a known cause: the same words and step as everywhere else (#2569).
    const [only, ...others] = summary.offlineMachines;
    const cause =
      only !== undefined && others.length === 0 ? summary.offlineCauses[only] : undefined;
    const key = cause === undefined ? undefined : OFFLINE_BY_CAUSE[cause];
    if (only !== undefined && key !== undefined) {
      lines.push(
        t("health.hostWaitOfflineCause", {
          step: t(`control.${key}`, { target: only }),
          count: summary.offline,
        }),
      );
    } else
      lines.push(
        summary.offlineMachines.length > 0
          ? tp("health.hostWaitOfflineOn", summary.offline, {
              host: machineList(summary.offlineMachines),
            })
          : tp("health.hostWaitOffline", summary.offline),
      );
  }
  if (summary.diskLow > 0) {
    lines.push(
      summary.diskMachines.length > 0
        ? tp("health.hostWaitDisk", summary.diskLow, { host: machineList(summary.diskMachines) })
        : tp("health.hostWaitDiskSome", summary.diskLow),
    );
  }
  if (summary.buildBudget > 0) {
    lines.push(
      summary.buildMachines.length > 0
        ? tp("health.hostWaitBuild", summary.buildBudget, {
            host: machineList(summary.buildMachines),
          })
        : tp("health.hostWaitBuildSome", summary.buildBudget),
    );
  }
  if (summary.osMismatch > 0) lines.push(tp("health.hostWaitOs", summary.osMismatch));
  const agent = summary.agentMissing + summary.loginExpired;
  if (agent > 0) lines.push(tp("health.hostWaitAgent", agent));
  if (summary.unexplained > 0) lines.push(tp("health.hostWaitCount", summary.unexplained));
  return lines;
}

export function sleepWaitLines(waits: readonly SleepWait[] = []): string[] {
  return waits.map(({ host, state }) => {
    if (host === null) return t("health.hostWaitSleeping");
    return t(state === "waking" ? "hosts.machineWaking" : "hosts.machineSleeping", { host });
  });
}

/** What the waits need in one sentence, for places with room for one line (#750). */
export function hostWaitHeadline(summary: HostWaitSummary): string {
  const [first, ...rest] = summary.unknown;
  if (first !== undefined && rest.length === 0) {
    return tp("health.hostWaitUnknownOne", first.count, { host: first.host });
  }
  if (first !== undefined) {
    return tp(
      "health.hostWaitUnknownMany",
      summary.unknown.reduce((sum, group) => sum + group.count, 0),
    );
  }
  const [line] = hostWaitReasonLines(summary);
  if (line !== undefined) return line;
  const [sleep] = sleepWaitLines(summary.sleepWaits);
  if (sleep !== undefined) return sleep;
  if (userWaitCount(summary) === 0 && summary.platforms.length > 0) {
    return platformLine(summary.platforms);
  }
  return tp("health.hostWaitCount", userWaitCount(summary));
}

/**
 * The status line of the waits (#1643): what waits and why, each reason in the words of
 * [`hostWaitHeadline`], instead of one sentence for all of them.
 */
export function hostWaitStatusText(summary: HostWaitSummary): string {
  const lines =
    summary.unknown.length > 0
      ? []
      : [...hostWaitReasonLines(summary), ...sleepWaitLines(summary.sleepWaits)];
  return lines.length > 0 ? lines.join(" ") : hostWaitHeadline(summary);
}
