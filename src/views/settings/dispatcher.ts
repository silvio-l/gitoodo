// Dispatcher settings (#368). Every rule lives in the core (`DispatcherForm::apply`); this only
// decides where a refusal shows and which text words it, with the limits the core sent.

import type {
  DispatchField,
  DispatcherForm,
  FieldError,
  MergeMethod,
  Problem,
} from "../../core/api";
import type { AgentRow } from "../../core/agent";
import type { AgentKind, DispatcherStatusReply } from "../../core/types";
import type { MessageKey } from "../../i18n";
import type { SaveState } from "./autoSave";
import { sameValue, splitLegacy } from "../../ui/pickerModel";

/** Fields of the form in display order; the others are only reported. */
const FORM_FIELDS: readonly Exclude<keyof DispatcherForm, "projects_folders">[] = [
  "max_workers",
  "usage_threshold_percent",
  "worker_pool_enabled",
  "codex_percent",
  "antigravity_percent",
  "gemini_percent",
  "opencode_percent",
  "pi_percent",
  "acp_percent",
  "redistribute",
  "pause_unknown_usage",
  "follow_up_approval",
  "resolver",
  "claude_code_program",
  "antigravity_program",
  "gemini_program",
  "codex_program",
  "opencode_program",
  "pi_program",
  "acp_program",
  "acp_args",
  "acp_guarded",
  "clone_root",
  "worktree_root",
  "merge_method",
  "repo_merge_methods",
  "trusted_authors",
  "keep_free_gb",
  "leftover_expiry_days",
  "remote_branch_grace_hours",
];

export const MERGE_LABELS: Readonly<Record<MergeMethod, MessageKey>> = {
  "fast-forward": "settings.dispatcherMergeFastForward",
  squash: "settings.dispatcherMergeSquash",
  merge: "settings.dispatcherMergeMerge",
  rebase: "settings.dispatcherMergeRebase",
};

export interface ProblemText {
  readonly key: MessageKey;
  readonly params: Readonly<Record<string, string | number>>;
}

/** The text of one refusal; limits and the refused login come from the core. */
export function problemText(problem: Problem): ProblemText {
  switch (problem.kind) {
    case "empty":
      return { key: "settings.dispatcherEmpty", params: {} };
    case "control":
      return { key: "settings.dispatcherControl", params: {} };
    case "number":
      return { key: "settings.dispatcherNumber", params: {} };
    case "range":
      return { key: "settings.dispatcherRange", params: { min: problem.min, max: problem.max } };
    case "at_least":
      return { key: "settings.dispatcherAtLeast", params: { min: problem.min } };
    case "branch_name":
      return { key: "settings.dispatcherBranch", params: {} };
    case "slug":
      return { key: "settings.dispatcherSlug", params: {} };
    case "login":
      return { key: "settings.dispatcherLogin", params: { login: problem.login } };
    case "overlap":
      return { key: "settings.dispatcherOverlap", params: {} };
    case "quote":
      return { key: "settings.dispatcherQuote", params: {} };
  }
}

function isFormField(
  field: DispatchField,
): field is Exclude<keyof DispatcherForm, "projects_folders"> {
  return (FORM_FIELDS as readonly DispatchField[]).includes(field);
}

/** The first problem of every form field, to show at the field. */
/**
 * Whether a clone folder is one of the user's own rather than Gitoodo's (`~/gitoodo/...`): missing
 * repos land there and Gitoodo's branches are created in the copies found there (#735).
 */
export function ownFolder(cloneRoot: string): boolean {
  const folder = cloneRoot.trim().replace(/\/+$/, "");
  if (folder === "") return false;
  return folder !== "~/gitoodo" && !folder.startsWith("~/gitoodo/");
}

export function errorsByField(
  errors: readonly FieldError[],
): Partial<Record<keyof DispatcherForm, Problem>> {
  const found: Partial<Record<keyof DispatcherForm, Problem>> = {};
  for (const { field, problem } of errors) {
    if (isFormField(field)) found[field] ??= problem;
  }
  return found;
}

/** Refusals of settings the form does not show (edited in the file); they block saving too. */
export function hiddenErrors(errors: readonly FieldError[]): FieldError[] {
  return errors.filter((e) => !isFormField(e.field));
}

/** `field` with its refusal cleared, once the user edits it again. */
export function withoutField(
  errors: readonly FieldError[],
  field: keyof DispatcherForm,
): FieldError[] {
  return errors.filter((e) => e.field !== field);
}

/**
 * The form one field's save sends (#935): the form as stored now, read fresh, with only that
 * field changed, so a save never writes back another field's older value or a refused text. Per
 * repository merge styles live in the repository settings (#926); an empty list keeps each.
 */
export function formWith<K extends keyof DispatcherForm>(
  stored: DispatcherForm,
  field: K,
  value: DispatcherForm[K],
): DispatcherForm {
  return { ...stored, [field]: value, repo_merge_methods: [] };
}

/** The form shown after a save: the stored values, except fields that still hold typed text. */
export function shownAfter(
  stored: DispatcherForm,
  draft: DispatcherForm,
  editing: ReadonlySet<keyof DispatcherForm>,
): DispatcherForm {
  const kept = Object.fromEntries([...editing].map((field) => [field, draft[field]]));
  return { ...stored, ...kept };
}

/**
 * What holds the way back (#1321): typed values that were refused stay only in the page, and a
 * failed save waits for "Try again"; leaving would drop either without a word. `null` once all is
 * stored. Every other change has saved by itself before the page asks.
 */
export function leaveBlock(
  errors: readonly FieldError[],
  editing: ReadonlySet<keyof DispatcherForm>,
  save: SaveState,
): "refused" | "failed" | null {
  if (errors.some((e) => isFormField(e.field) && editing.has(e.field))) return "refused";
  return save === "failed" ? "failed" : null;
}

/**
 * The refusals after the save of `field`: its own are replaced by the reply's (none once saved),
 * the others stay at their fields. A saved file has no refusal outside the form any more.
 */
export function errorsAfter(
  current: readonly FieldError[],
  field: keyof DispatcherForm,
  reply: readonly FieldError[],
): FieldError[] {
  const replaced = new Set<string>([field, ...reply.map((e) => e.field)]);
  const kept = current.filter((e) => !replaced.has(e.field) && isFormField(e.field));
  return [...kept, ...reply];
}

/**
 * When a saved change takes effect: the dispatcher reads the file every round, so a running one
 * picks it up without a restart; otherwise at its next start. `null` where none can run.
 */
export function applyNote(state: DispatcherStatusReply["state"] | null): MessageKey | null {
  switch (state) {
    case "running":
      return "settings.dispatcherAppliesNextRound";
    case "offline":
      return "settings.dispatcherAppliesAtStart";
    case "unsupported":
    case null:
      return null;
  }
}

/**
 * The trusted authors in `value` (the field as typed) that the core found not active (#943), in
 * the order of the field. A login removed from the draft drops out at once.
 */
export function quietListed(value: string, quiet: readonly string[]): string[] {
  return splitLegacy(value, true).filter((login) => quiet.some((q) => sameValue(q, login)));
}

/** `value` without `login`, written as the picker writes the field. */
export function withoutLogin(value: string, login: string): string {
  return splitLegacy(value, true)
    .filter((l) => !sameValue(l, login))
    .join(", ");
}

/** The program field of each agent (#963), in the order of the agent pickers. */
export const PROGRAM_FIELD: Readonly<Record<AgentKind, `${AgentKind}_program`>> = {
  claude_code: "claude_code_program",
  codex: "codex_program",
  antigravity: "antigravity_program",
  gemini: "gemini_program",
  opencode: "opencode_program",
  pi: "pi_program",
  acp: "acp_program",
};

/**
 * Whether an agent's program field shows (#963): agents are found by themselves, so only one a
 * worker would start on but that was not found, or one whose path is set (to change or clear it).
 */
export function showsProgram(
  kind: AgentKind,
  used: ReadonlySet<AgentKind>,
  row: AgentRow | undefined,
  stored: DispatcherForm,
): boolean {
  if ((stored[PROGRAM_FIELD[kind]] ?? "").trim() !== "") return true;
  return used.has(kind) && row?.state === "not_installed";
}
