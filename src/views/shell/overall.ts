// The overall state in the header (#878): in every view, one glance says whether everything runs
// or what needs the user, and a click goes there. Pure logic.
//
// "Needs you" is one set (docs/counters.md): what waits for the user in repos with the autopilot
// on (questions, tasks, approvals; the core's `Counts::total`), the merges a repository setting
// refuses, the workers' proposals for the memory waiting as "Remember?" cards (#2236, counted but
// never notified) and the parts of the status only the user can fix. The header's number, the badge on
// "Asked of me" and what that page lists on landing are this set; a click on the number lands
// there. What waits in repos without the autopilot stays behind the page's quiet "more" and never
// feeds the number.

import { t, tp } from "../../i18n";
import { attentionParts, type ComponentHealth, type Health } from "../status/model";

export interface Overall {
  readonly kind: "ok" | "needs" | "halted" | "paused";
  readonly label: string;
  /**
   * Where a click goes: "Asked of me", which lists everything the number counts; the start page
   * while nothing needs the user. A full disk goes to Settings › Storage (#970).
   */
  readonly target: "questions" | "home" | "storage";
}

/**
 * Parts of the status that need the user (#919, #970), as "Asked of me" lists them with their
 * fixing action. A disk running low is left out: it has its own entry in the status bar, its own
 * notification and its problem on the status page.
 */
export function countedParts(health: Health): readonly ComponentHealth[] {
  return attentionParts(health, null).filter((part) => {
    const problem = part.lastError?.problem;
    return problem !== "disk_low" && problem !== "disk_critical";
  });
}

/** How many parts of the status count as "needs you" ([`countedParts`]). */
export function countedFailing(health: Health): number {
  return countedParts(health).length;
}

/**
 * The one "needs you" number of the header and the badge: the core's `Counts::total` in scope
 * (`null` until it is known), the merges a repository setting refuses still to fix
 * (`waitingBlocks`), the parts of the status only the user can fix ([`countedParts`]) and the
 * "Remember?" cards (`memory`, #2236).
 */
export function needsYouTotal(
  questions: number | null,
  blocks: number,
  failing: number,
  memory = 0,
): number | null {
  return questions === null ? null : questions + blocks + failing + memory;
}

/**
 * What the header's "needs you" number is made of (#1043), for its tooltip: the repos' part (the
 * sum of the marks in the sidebar), refused merges and status problems, each only when above zero,
 * so the number never differs from the marks without saying why.
 */
export function needsYouHint(repos: number, blocks: number, failing: number, memory = 0): string {
  const parts = [
    ...(repos > 0 ? [t("shell.overallNeedsRepos", { count: repos })] : []),
    ...(blocks > 0 ? [t("shell.overallNeedsBlocks", { count: blocks })] : []),
    ...(memory > 0 ? [t("shell.overallNeedsMemory", { count: memory })] : []),
    ...(failing > 0 ? [t("shell.overallNeedsStatus", { count: failing })] : []),
  ];
  return parts.length === 0
    ? t("shell.overallHint")
    : t("shell.overallNeedsHint", { parts: parts.join(" · ") });
}

/**
 * The overall state from what needs the user ([`needsYouTotal`]) and the emergency stop. `null`
 * until the questions are counted, so the header never claims "All running" before it knows.
 */
export function overallState(input: {
  readonly halted: boolean;
  readonly questions: number | null;
  readonly failing: number;
  readonly blocks?: number;
  /** "Remember?" cards waiting (#2236). */
  readonly memory?: number;
  /** This computer's disk is almost full and its workers are paused (#970). */
  readonly diskFull?: boolean;
}): Overall | null {
  if (input.halted) return { kind: "halted", label: t("shell.overallHalted"), target: "home" };
  const needs = needsYouTotal(input.questions, input.blocks ?? 0, input.failing, input.memory ?? 0);
  if (needs === null) return null;
  // Not "All running" while the workers wait for space; still no "needs you" count (#970).
  if (needs === 0 && input.diskFull === true) {
    return { kind: "paused", label: t("shell.overallDiskFull"), target: "storage" };
  }
  if (needs === 0) return { kind: "ok", label: t("shell.overallOk"), target: "home" };
  // Everything the number counts is listed on "Asked of me" (#919).
  return { kind: "needs", label: tp("shell.overallNeeds", needs), target: "questions" };
}
