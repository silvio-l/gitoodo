// The cards of merges a repository setting refuses (#942): which text names the cause, what to
// change in the forge setting, and how a failed "Allow the merge account" reads. A refusal no rule
// explains and a run of server errors (#1880) also say what was found fine, quote the forge and
// offer "Open PR" and "Try again". A required check that reports elsewhere but did not run for the
// head (`check_not_run`) is no setting: the card comes only after Gitoodo started it again without
// result, says so and offers "Start the check again". A check that reports nowhere
// (`check_missing`) explains what a required check is and the two ways out, and leads to the
// repository's setup check. A merge Gitoodo holds for the repository's promises (`promise`,
// #2349) lists them with why each holds it, opens the pull request and the promises guide.

import type { MergeBlockEntry, MergeBlockFine } from "../../core/api";
import type { MessageKey } from "../../i18n";

/** One text of a card with its variables. */
export interface Line {
  readonly key: MessageKey;
  readonly vars: Readonly<Record<string, string>>;
}

/** Only causes in the settings make a card; the orchestrator fixes the others by itself. */
export function shownBlocks(entries: readonly MergeBlockEntry[]): readonly MergeBlockEntry[] {
  return entries.filter((e) => e.block.cause !== "outdated" && e.block.cause !== "check_failing");
}

/**
 * The cards that still need the user and so count as "needs you" (#919): shown, and not fixed
 * yet (a fixed card only confirms the change until the next merge attempt).
 */
export function waitingBlocks(entries: readonly MergeBlockEntry[]): readonly MergeBlockEntry[] {
  return shownBlocks(entries).filter((e) => !e.fixed);
}

function vars(entry: MergeBlockEntry): Readonly<Record<string, string>> {
  const b = entry.block;
  return {
    login: b.login,
    branch: b.branch,
    rule: b.rule ?? b.branch,
    checks: (b.checks ?? []).join(", "),
    reruns: String(b.reruns ?? 0),
    required: String(b.required_approvals ?? 0),
    approvals: String(b.approvals ?? 0),
  };
}

/** What refuses the merge. */
export function causeLine(entry: MergeBlockEntry): Line {
  const key: MessageKey = (() => {
    switch (entry.block.cause) {
      case "merge_allowlist":
        return "mergeBlocks.causeAllowlist";
      case "check_missing":
        // Only claim "nowhere else" where Gitoodo looked.
        return entry.block.looked_elsewhere === true
          ? "mergeBlocks.causeCheckMissing"
          : "mergeBlocks.causeCheckMissingUnseen";
      case "check_not_run":
        return entry.block.behind === true
          ? "mergeBlocks.causeCheckBehind"
          : "mergeBlocks.causeCheckNotRun";
      case "approvals":
        return "mergeBlocks.causeApprovals";
      case "unreadable":
        // GitLab rules are not read at all; elsewhere it takes admin rights.
        return entry.block.forge === "gitlab"
          ? "mergeBlocks.causeNotChecked"
          : "mergeBlocks.causeUnreadable";
      case "server":
        return "mergeBlocks.causeServer";
      case "promise":
        return "mergeBlocks.causePromise";
      default:
        return "mergeBlocks.causeUnknown";
    }
  })();
  return { key, vars: vars(entry) };
}

/** Whether a setting refuses every merge, so Gitoodo stops trying until it changes. */
export function inSettings(entry: MergeBlockEntry): boolean {
  const cause = entry.block.cause;
  return cause === "merge_allowlist" || cause === "check_missing" || cause === "approvals";
}

const FINE_KEYS: Readonly<Record<MergeBlockFine, MessageKey>> = {
  allowlist: "mergeBlocks.fineAllowlist",
  checks: "mergeBlocks.fineChecks",
  approvals: "mergeBlocks.fineApprovals",
  up_to_date: "mergeBlocks.fineUpToDate",
};

/** What was read and found fine, for a refusal no rule explains (#1880); unknown items are left out. */
export function fineLines(entry: MergeBlockEntry): readonly Line[] {
  if (entry.block.cause !== "unknown") return [];
  const v = vars(entry);
  return (entry.block.fine ?? []).flatMap((item) => {
    const key = FINE_KEYS[item] as MessageKey | undefined;
    return key === undefined ? [] : [{ key, vars: v }];
  });
}

/**
 * The forge's own answer, for a refusal no rule explains and for server errors (#1880): quoted
 * when it gave one, else that it gave none. `null` for the other causes.
 */
export function messageLine(entry: MergeBlockEntry): Line | null {
  const cause = entry.block.cause;
  if (cause !== "unknown" && cause !== "server") return null;
  const message = entry.block.message?.trim() ?? "";
  return message === ""
    ? { key: "mergeBlocks.forgeSaysNothing", vars: {} }
    : { key: "mergeBlocks.forgeSays", vars: { message } };
}

/**
 * What a required check is and the two ways out, for a check that reports nowhere: the
 * explanation, the heading of the choices, then each choice with its consequence. Empty for the
 * other causes.
 */
export function guidanceLines(entry: MergeBlockEntry): readonly Line[] {
  if (entry.block.cause !== "check_missing") return [];
  const v = vars(entry);
  return [
    { key: "mergeBlocks.missingWhat", vars: v },
    { key: "mergeBlocks.missingChoices", vars: v },
    { key: "mergeBlocks.missingChoiceReport", vars: v },
    { key: "mergeBlocks.missingChoiceDrop", vars: v },
  ];
}

/**
 * The promises a merge held for them waits on (#2349), each with why: not run or failed. Empty
 * for the other causes.
 */
export function promiseLines(entry: MergeBlockEntry): readonly Line[] {
  if (entry.block.cause !== "promise") return [];
  return (entry.block.promises ?? []).map((p) => ({
    key: p.unmet === "failed" ? "mergeBlocks.promiseFailed" : "mergeBlocks.promiseNotRun",
    vars: { promise: p.promise },
  }));
}

/** A merge held for promises opens its pull request from the card. */
export function opensPull(entry: MergeBlockEntry): boolean {
  return canRetry(entry) || entry.block.cause === "promise";
}

/**
 * A merge held for promises offers "Run the check" and "Merge anyway" (#3003) once the card
 * knows its head commit (entries written before do not).
 */
export function promiseActions(entry: MergeBlockEntry): boolean {
  return entry.block.cause === "promise" && (entry.block.head ?? "") !== "";
}

/** What Gitoodo tried for a check that did not run for the head; `null` for the other causes. */
export function triedLine(entry: MergeBlockEntry): Line | null {
  if (entry.block.cause !== "check_not_run") return null;
  if (entry.block.rerun_failed === true) return { key: "mergeBlocks.notRunFailed", vars: {} };
  return (entry.block.reruns ?? 0) > 0
    ? { key: "mergeBlocks.notRunTried", vars: vars(entry) }
    : null;
}

/**
 * "Try again" helps where nothing in the settings was found wrong (#1880); for a check that did
 * not run for the head it starts the check again.
 */
export function canRetry(entry: MergeBlockEntry): boolean {
  const cause = entry.block.cause;
  return cause === "unknown" || cause === "server" || cause === "check_not_run";
}

/** The label of the retry button and the note while the request waits. */
export function retryTexts(entry: MergeBlockEntry): {
  readonly label: MessageKey;
  readonly requested: MessageKey;
} {
  return entry.block.cause === "check_not_run"
    ? { label: "mergeBlocks.rerun", requested: "mergeBlocks.rerunRequested" }
    : { label: "mergeBlocks.retry", requested: "mergeBlocks.retryRequested" };
}

/** A check that reports nowhere leads to the repository's setup check (its readiness list). */
export function opensSetup(entry: MergeBlockEntry): boolean {
  return entry.block.cause === "check_missing";
}

/** The pull request on the forge, or `null` for an entry written before it carried one. */
export function pullUrl(entry: MergeBlockEntry): string | null {
  const url = entry.block.pull_url ?? "";
  return url === "" ? null : url;
}

/**
 * A server error and a check that did not run for the head have nothing to change in the
 * settings: their cards link no setting.
 */
export function linksSetting(entry: MergeBlockEntry): boolean {
  const cause = entry.block.cause;
  return cause !== "server" && cause !== "check_not_run" && cause !== "promise";
}

/** What to change in the forge setting the card links to. */
export function hintLine(entry: MergeBlockEntry): Line {
  const key: MessageKey = (() => {
    switch (entry.block.cause) {
      case "merge_allowlist":
        return "mergeBlocks.hintAllowlist";
      case "check_missing":
        return "mergeBlocks.hintCheckMissing";
      case "check_not_run":
        return entry.block.behind === true
          ? "mergeBlocks.hintCheckBehind"
          : "mergeBlocks.hintCheckNotRun";
      case "approvals":
        return "mergeBlocks.hintApprovals";
      case "server":
        return "mergeBlocks.hintServer";
      case "unknown":
        return "mergeBlocks.hintUnknown";
      case "promise":
        return "mergeBlocks.hintPromise";
      default:
        return "mergeBlocks.hintRule";
    }
  })();
  return { key, vars: vars(entry) };
}

/** The card's one action shows only where it can work. */
export function canAllow(entry: MergeBlockEntry): boolean {
  return entry.block.fixable && entry.block.cause === "merge_allowlist" && !entry.fixed;
}

/** A refused fix: no admin rights read differently from any other failure. */
export function fixFailure(err: unknown): MessageKey {
  const kind =
    typeof err === "object" && err !== null && "kind" in err && typeof err.kind === "string"
      ? err.kind
      : "";
  return kind === "token_forbidden" ? "mergeBlocks.noAdmin" : "mergeBlocks.failed";
}

/**
 * The guide the card links under the docs base: "Promises" for a merge they hold (#2349), else
 * "Branch rules that work with the autopilot".
 */
export function guideUrl(docsBase: string, entry?: MergeBlockEntry): string {
  const page = entry?.block.cause === "promise" ? "promises" : "branch-rules";
  return `${docsBase.endsWith("/") ? docsBase : `${docsBase}/`}dev/${page}/`;
}

/** The label of the card's guide link. */
export function guideLabel(entry: MergeBlockEntry): MessageKey {
  return entry.block.cause === "promise" ? "mergeBlocks.guidePromises" : "mergeBlocks.guide";
}

/** A stable key of one card. */
export function blockKey(entry: MergeBlockEntry): string {
  return `${entry.account}|${entry.repo}|${String(entry.pull)}`;
}
