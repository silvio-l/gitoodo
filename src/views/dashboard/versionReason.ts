// The reason of a version suggestion (#1142, rule 7) in the person's language: which issues raise
// which part, or why there is no suggestion. The core sends the reason as data (`Basis`); its
// English `summary` stays for the CLI and logs.

import type {
  VersionBasis,
  VersionFailure,
  VersionOutcome,
  VersionPart,
  VersionSuggestion,
} from "../../core/api";
import { t, type MessageKey } from "../../i18n";

const PART: Readonly<Record<VersionPart, MessageKey>> = {
  patch: "releaseSetup.partPatch",
  minor: "releaseSetup.partMinor",
  major: "releaseSetup.partMajor",
};

/** How many issue numbers the reason names before "…". */
const SHOWN_ISSUES = 5;

/**
 * `#12, #15` – the first {@link SHOWN_ISSUES} numbers, then an ellipsis; left to right in an
 * isolate of its own, so a right-to-left sentence keeps the numbers in order.
 */
export function issueList(issues: readonly number[]): string {
  const shown = issues.slice(0, SHOWN_ISSUES).map((n) => `#${String(n)}`);
  const list = issues.length > SHOWN_ISSUES ? `${shown.join(", ")}, …` : shown.join(", ");
  return `\u2066${list}\u2069`;
}

/** Why the suggested version is what it is, as one or two sentences. */
export function versionReason(basis: VersionBasis): string {
  switch (basis.kind) {
    case "first":
      return t("releasePlan.whyFirst");
    case "counted":
      return t("releasePlan.whyCounted");
    case "calendar":
      return t(basis.same_period ? "releasePlan.whyPeriodNext" : "releasePlan.whyPeriodFirst");
    case "script":
      return t("releasePlan.whyScript");
    case "raised": {
      const applied = t(PART[basis.applied]);
      if (basis.issues.length === 0) return t("releasePlan.whyDefault", { part: applied });
      const raised = t("releasePlan.whyRaised", { part: applied, issues: issueList(basis.issues) });
      if (basis.below_one) return `${raised} ${t("releasePlan.whyBelowOne", { part: applied })}`;
      if (basis.applied !== basis.part) {
        return `${raised} ${t("releasePlan.whyNoPart", { part: t(PART[basis.part]) })}`;
      }
      return raised;
    }
  }
}

/** The failure kinds of `version::VersionFailure`, plus `forge` for a failed request. */
const FAILURE: Readonly<Record<string, MessageKey>> = {
  config: "releasePlan.failConfig",
  conflict: "releasePlan.failConflict",
  script_not_run: "releasePlan.failScriptNotRun",
  script: "releasePlan.failScript",
  forge: "releasePlan.failForge",
};

/** Why there is no suggestion, with the hint to type the version oneself. */
function versionFailure(kind: string): string {
  return t("releasePlan.suggestNone", { reason: t(FAILURE[kind] ?? "releasePlan.failForge") });
}

/**
 * The details of a failure under its sentence: the config's problems, or the message with a
 * failed script's stdout and stderr; empty when there is nothing more to say.
 */
export function failureDetail(failure: VersionFailure): string {
  if (failure.kind === "config") return failure.problems.map((p) => p.message).join("\n");
  const parts: string[] = [failure.message];
  if (failure.kind === "script") {
    if (failure.stdout.trim() !== "") parts.push(`stdout:\n${failure.stdout.trimEnd()}`);
    if (failure.stderr.trim() !== "") parts.push(`stderr:\n${failure.stderr.trimEnd()}`);
  }
  return parts.filter((part) => part.trim() !== "").join("\n\n");
}

/** The reason of `suggestion`, with the last version it counts on. */
function suggestionReason(suggestion: VersionSuggestion): string {
  const reason = versionReason(suggestion.basis);
  const last = suggestion.last;
  return last == null ? reason : `${reason} ${t("releasePlan.whyLast", { version: last.version })}`;
}

/** What the name dialog shows of a suggestion: the version and its reason, or the failure. */
export type SuggestionView =
  | { readonly state: "loading" }
  | {
      readonly state: "suggested";
      readonly version: string;
      readonly reason: string;
      /** What the repository's script wrote to stderr; empty for the other schemes. */
      readonly log: string;
    }
  | {
      readonly state: "failed";
      readonly text: string;
      /** The details (problems, the script's output); empty without any. */
      readonly detail: string;
      /** The script failed: its output is open from the start. */
      readonly script: boolean;
    };

/**
 * The view of `outcome`; `null` for a request that failed (the forge, the connection). A
 * failure never carries a version.
 */
export function suggestionView(outcome: VersionOutcome | null): SuggestionView {
  if (outcome === null) {
    return { state: "failed", text: versionFailure("forge"), detail: "", script: false };
  }
  if (outcome.outcome === "failed") {
    const failure = outcome.failure;
    return {
      state: "failed",
      text: versionFailure(failure.kind),
      detail: failureDetail(failure),
      script: failure.kind === "script",
    };
  }
  return {
    state: "suggested",
    version: outcome.suggestion.version,
    reason: suggestionReason(outcome.suggestion),
    log: (outcome.suggestion.script_log ?? "").trimEnd(),
  };
}
