// The words of triage's system row and its status bar entry (#1471), from `triageLine`: one plain
// sentence per state, the day's calls only in the tooltip.

import type { TriageLine } from "../../core/triage";
import { formatClock, formatCount, formatElapsed, formatSoon, t } from "../../i18n";

const MINUTE_MS = 60_000;
const DAY_MS = 86_400_000;

/** The issue a call runs on: "#812" in one repository, "whispaste #812" across all of them. */
function issueText(issue: { readonly repo: string; readonly number: number }, all: boolean) {
  const number = `#${String(issue.number)}`;
  return all ? `${issue.repo} ${number}` : number;
}

/** When a used-up cap goes on: "continues tomorrow from 01:00", or the day and time further out. */
export function resumeText(resetsAt: number, now: number): string {
  const day = (ms: number) => {
    const d = new Date(ms);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  };
  const days = Math.round((day(resetsAt) - day(now)) / DAY_MS);
  return days === 1
    ? t("triage.resumesTomorrow", { time: formatClock(resetsAt) })
    : t("triage.resumesAt", { time: formatSoon(resetsAt, now) });
}

/**
 * The row's sentence after the "Triage" mark: "sorts older issues · 53 of 141 · ~15 min left",
 * "sorts new issues: #1512", or why it waits and when it goes on.
 */
export function triageText(line: TriageLine, all: boolean, now: number): string {
  switch (line.kind) {
    case "backlog": {
      const parts = [
        t("triage.olderIssues"),
        t("triage.progress", { done: formatCount(line.done), total: formatCount(line.total) }),
      ];
      if (line.etaMs !== null) {
        parts.push(t("triage.timeLeft", { time: formatElapsed(Math.max(line.etaMs, MINUTE_MS)) }));
      }
      return parts.join(" · ");
    }
    case "new":
      return line.issue === null
        ? t("triage.newIssues")
        : t("triage.newIssue", { issue: issueText(line.issue, all) });
    case "waiting":
      return line.reason === "budget" && line.resetsAt !== null
        ? t("triage.waitBudget", { resume: resumeText(line.resetsAt, now) })
        : t("triage.waitUsage");
  }
}

/** The row's tooltip: what triage is, and the day's calls for whoever wants the number. */
export function triageTitle(line: TriageLine): string {
  return `${t("triage.systemHint")}\n${t("triage.todayCalls", { used: formatCount(line.used) })}`;
}

/** The progress of the older issues for the thin bar, 0 to 1; `null` in the other states. */
export function triageProgress(line: TriageLine): number | null {
  if (line.kind !== "backlog" || line.total === 0) return null;
  return line.done / line.total;
}

/** Whether the user can do something about the wait: raise the cap they chose. */
export function triageCanRaise(line: TriageLine): boolean {
  return line.kind === "waiting" && line.reason === "budget";
}

/**
 * The status bar's short entry, in the row's words: the older issues' progress, the new issue a
 * call runs on, or a used-up cap; `null` otherwise, so the bar stays quiet.
 */
export function triageFooter(line: TriageLine | null): string | null {
  if (line === null) return null;
  switch (line.kind) {
    case "backlog":
      return t("triage.footerOlder", {
        done: formatCount(line.done),
        total: formatCount(line.total),
      });
    case "new":
      return line.issue === null
        ? null
        : t("triage.footerNew", { issue: issueText(line.issue, true) });
    case "waiting":
      return line.reason === "budget" ? t("triage.footerBudget") : null;
  }
}
