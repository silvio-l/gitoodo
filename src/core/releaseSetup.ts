// The release settings beyond the steps (release management rules 4 to 8 and 14, #1147): the
// version logic, the assignment rules with their suggestions, and the ready-made setups and
// version schemes the settings start from. The core keeps, checks and evaluates all of it; the
// window edits a copy and saves it through the same commands.

import { invoke } from "../platform/platform";
import { reportInvokeError } from "./log";
import type { ReleaseStep, StepProblem } from "./releaseRun";

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

// ---------------------------------------------------------------------------------------------
// Version logic (`version.rs`)
// ---------------------------------------------------------------------------------------------

export type Part = "patch" | "minor" | "major";
export const PARTS: readonly Part[] = ["patch", "minor", "major"];

export type RaiseSource = "label" | "type";

/** An issue with this label (or native type) raises `part`. */
export interface Raise {
  readonly source: RaiseSource;
  readonly name: string;
  readonly part: Part;
}

export type Preset = "plain" | "prefixed" | "issue_types";
export const PRESETS: readonly Preset[] = ["plain", "prefixed", "issue_types"];

export type Scheme =
  | { readonly kind: "semver" }
  | { readonly kind: "calendar"; readonly pattern: string }
  | { readonly kind: "build" }
  | { readonly kind: "pattern"; readonly pattern: string }
  | { readonly kind: "script"; readonly command: string };

export type SchemeKind = Scheme["kind"];
export const SCHEME_KINDS: readonly SchemeKind[] = [
  "semver",
  "calendar",
  "build",
  "pattern",
  "script",
];

export interface VersionConfig {
  readonly scheme: Scheme;
  /** Own rules; absent when there are none. */
  readonly raises?: readonly Raise[];
  readonly presets: readonly Preset[];
  readonly default_part: Part;
  /** What goes before the version in the release's tag (`v` → `v1.5.6`); absent or empty: none. */
  readonly tag_prefix?: string;
}

/** `field` names the place (`scheme.pattern`, `raises[2].name`); `code` is stable. */
export interface VersionProblem {
  readonly field: string;
  readonly code: string;
  readonly message: string;
}

export type VersionConfigSave =
  | { readonly outcome: "saved"; readonly config: VersionConfig }
  | { readonly outcome: "invalid"; readonly problems: readonly VersionProblem[] };

export function versionConfig(account: string, repo: string): Promise<VersionConfig> {
  return call<VersionConfig>("version_config", { account, repo });
}

export function versionConfigValidate(config: VersionConfig): Promise<VersionProblem[]> {
  return call<VersionProblem[]>("version_config_validate", { config });
}

/** Stores the version logic of `repo`; `null` goes back to the default (SemVer). */
export function setVersionConfig(
  account: string,
  repo: string,
  config: VersionConfig | null,
): Promise<VersionConfigSave> {
  return call<VersionConfigSave>("set_version_config", { account, repo, config });
}

/**
 * The release's tag name like the core's `version::tag_name`: the prefix before the version,
 * never twice (`v` and `v1.5.6` stay `v1.5.6`). An empty prefix names the tag like the version.
 */
export function tagName(prefix: string | undefined, version: string): string {
  const p = prefix ?? "";
  if (p === "") return version;
  const rest = version.startsWith(p) ? version.slice(p.length) : null;
  return rest !== null && /^\d/.test(rest) ? version : `${p}${version}`;
}

/**
 * The tag prefix most of the repository's version tags have, to offer in the settings; `null`
 * when there is none to offer or the tags cannot be read. Never stored by itself.
 */
export async function versionTagPrefixSuggestion(
  account: string,
  repo: string,
): Promise<string | null> {
  try {
    return await invoke<string | null>("version_tag_prefix_suggestion", { account, repo });
  } catch {
    return null;
  }
}

// ---------------------------------------------------------------------------------------------
// Assignment rules (`assignment.rs`)
// ---------------------------------------------------------------------------------------------

export type Attribute = "label" | "state" | "author" | "origin" | "age" | "priority" | "issue_type";
export const ATTRIBUTES: readonly Attribute[] = [
  "label",
  "state",
  "author",
  "origin",
  "age",
  "priority",
  "issue_type",
];

export interface Condition {
  readonly attribute: string;
  readonly value?: string;
  readonly at_least?: number;
  readonly at_most?: number;
}

export type Combine = "all" | "any";
export type Effect = "assign" | "suggest";
export type RuleTemplateId = "follow_ups" | "urgent" | "bugs";

export type Target =
  | { readonly kind: "next" }
  | { readonly kind: "parent" }
  | { readonly kind: "named"; readonly title: string };

export interface AssignmentRule {
  readonly id: string;
  readonly name?: string;
  /** Absent means on. */
  readonly enabled?: boolean;
  readonly combine?: Combine;
  readonly conditions?: readonly Condition[];
  readonly target: Target;
  readonly effect: Effect;
  readonly template?: RuleTemplateId;
}

/** `field` names the place (`rules[1].conditions[0].value`); `code` is stable. */
export interface RuleProblem {
  readonly field: string;
  readonly code: string;
  readonly message: string;
}

export interface ReleaseRules {
  readonly rules: readonly AssignmentRule[];
  /** They are the defaults; the repository has no list of its own. */
  readonly defaults: boolean;
}

export type ReleaseRulesSave =
  | {
      readonly outcome: "saved";
      readonly rules: readonly AssignmentRule[];
      readonly warnings: readonly RuleProblem[];
    }
  | { readonly outcome: "invalid"; readonly problems: readonly RuleProblem[] };

export function releaseRules(account: string, repo: string): Promise<ReleaseRules> {
  return call<ReleaseRules>("release_rules", { account, repo });
}

export function releaseRulesValidate(rules: readonly AssignmentRule[]): Promise<RuleProblem[]> {
  return call<RuleProblem[]>("release_rules_validate", { rules });
}

/** Stores the rules of `repo`; `null` goes back to the default rules. */
export function setReleaseRules(
  account: string,
  repo: string,
  rules: readonly AssignmentRule[] | null,
): Promise<ReleaseRulesSave> {
  return call<ReleaseRulesSave>("set_release_rules", { account, repo, rules });
}

/** Where a suggestion puts an issue: the next release without a version, or a milestone. */
type Place = { readonly kind: "next" } | { readonly kind: "milestone"; readonly id: number };

/** An issue a suggesting rule would put into a release. */
export interface RuleSuggestion {
  readonly issue: number;
  readonly title: string;
  readonly html_url: string;
  readonly place: Place;
  /** The release's title (a version, or the name of `release:next`). */
  readonly release: string;
  readonly rule: string;
  /** The rule's own name; absent for a template rule nobody renamed. */
  readonly rule_name?: string;
  /** The template the rule comes from. */
  readonly template?: RuleTemplateId;
  readonly since: string;
}

export interface RepoSuggestions {
  readonly account_id: string;
  readonly full_name: string;
  readonly suggestions: readonly RuleSuggestion[];
}

/** The waiting suggestions of every repository. */
export function releaseSuggestions(): Promise<RepoSuggestions[]> {
  return call<RepoSuggestions[]>("release_suggestions", { account: null, repo: null });
}

/** Approves a suggestion: the issue goes into the release. `null`: it was in one meanwhile. */
export function approveSuggestion(
  account: string,
  repo: string,
  issue: number,
): Promise<{ readonly release: string } | null> {
  return call<{ readonly release: string } | null>("release_suggestion_approve", {
    account,
    repo,
    issue,
  });
}

/** Dismisses a suggestion: no rule puts the issue into that release again. */
export function dismissSuggestion(account: string, repo: string, issue: number): Promise<void> {
  return call<undefined>("release_suggestion_dismiss", { account, repo, issue });
}

// ---------------------------------------------------------------------------------------------
// Templates (`release_templates.rs`)
// ---------------------------------------------------------------------------------------------

export type SetupId =
  "tag_only" | "tag_and_release" | "library" | "web_service" | "desktop_app" | "release_session";

/** A ready-made setup with every part of the release settings. */
/** The command steps of the setups by their stable id (`SetupCommand` in the core). */
export type SetupCommandId =
  "build" | "upload" | "publish_release" | "package_managers" | "stores" | "publish_package";

/** A step of a setup; a command step names its id, the window names it in its language. */
export type TemplateStep = ReleaseStep & { readonly template?: SetupCommandId };

export interface SetupTemplate {
  readonly id: SetupId;
  /** English name; the window shows its own text. */
  readonly name: string;
  readonly version: VersionConfig;
  readonly rules: readonly AssignmentRule[];
  readonly steps: readonly TemplateStep[];
  /** English; absent: the default task of the release session. The window shows its own text. */
  readonly session_task?: string;
}

export interface ReleaseTemplates {
  readonly setups: readonly SetupTemplate[];
  readonly schemes: readonly Scheme[];
  readonly rules: readonly AssignmentRule[];
}

export function releaseTemplates(): Promise<ReleaseTemplates> {
  return call<ReleaseTemplates>("release_templates");
}

/** The problems of a step list without storing it. */
export function releaseStepsValidate(steps: readonly ReleaseStep[]): Promise<StepProblem[]> {
  return call<StepProblem[]>("release_steps_validate", { steps });
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

/** The scheme of `kind`, keeping the pattern or command where the kind has one. */
export function schemeOf(kind: SchemeKind, from: Scheme, templates: readonly Scheme[]): Scheme {
  const first = templates.find((s) => s.kind === kind);
  switch (kind) {
    case "semver":
    case "build":
      return { kind };
    case "calendar":
    case "pattern": {
      const kept = from.kind === kind ? from.pattern : null;
      const example = first?.kind === kind ? first.pattern : "";
      return { kind, pattern: kept ?? example };
    }
    case "script": {
      const example = first?.kind === "script" ? first.command : "";
      return { kind, command: from.kind === "script" ? from.command : example };
    }
  }
}

/** The example patterns of a calendar or free pattern scheme. */
export function patternExamples(kind: SchemeKind, templates: readonly Scheme[]): string[] {
  return templates.flatMap((s) =>
    s.kind === kind && (s.kind === "calendar" || s.kind === "pattern") ? [s.pattern] : [],
  );
}

/** Whether the issues' raises matter for `scheme` (calendar and build number ignore them). */
export function usesRaises(scheme: Scheme): boolean {
  return scheme.kind === "semver" || scheme.kind === "pattern" || scheme.kind === "script";
}

/** A fresh condition on `attribute` with a value that already holds for many issues. */
export function newCondition(attribute: Attribute): Condition {
  switch (attribute) {
    case "state":
      return { attribute, value: "open" };
    case "origin":
      return { attribute, value: "follow_up_in_release" };
    case "age":
      return { attribute, at_least: 30 };
    case "priority":
      return { attribute, at_most: 1 };
    default:
      return { attribute, value: "" };
  }
}

/** An id not used by `rules`, from `base` (`bugs`, `bugs-2`, …). */
export function freeRuleId(rules: readonly AssignmentRule[], base: string): string {
  const taken = new Set(rules.map((r) => r.id.trim().toLowerCase()));
  if (!taken.has(base.toLowerCase())) return base;
  for (let n = 2; ; n += 1) {
    const id = `${base}-${String(n)}`;
    if (!taken.has(id.toLowerCase())) return id;
  }
}

/** A new rule of the person: one label condition, suggesting for the next release. */
export function newRule(rules: readonly AssignmentRule[]): AssignmentRule {
  return {
    id: freeRuleId(rules, "rule"),
    combine: "all",
    conditions: [newCondition("label")],
    target: { kind: "next" },
    effect: "suggest",
  };
}

/**
 * The template a rule is named by, `null` when it has a name of its own. A template rule nobody
 * renamed has no name, or the core's English one (`templates`); the window names it in its
 * language by the template id, never by the English text.
 */
export function namedByTemplate(
  template: RuleTemplateId | undefined,
  name: string | undefined,
  templates: readonly AssignmentRule[],
): RuleTemplateId | null {
  if (template === undefined) return null;
  if (name === undefined || name.trim() === "") return template;
  return templates.some((r) => r.template === template && r.name === name) ? template : null;
}

/**
 * The rules as they are stored: a template rule nobody renamed keeps no name, so a later core
 * text never leaves an old English name behind.
 */
export function withoutTemplateNames(
  rules: readonly AssignmentRule[],
  templates: readonly AssignmentRule[],
): AssignmentRule[] {
  return rules.map((rule) => {
    if (rule.name === undefined || namedByTemplate(rule.template, rule.name, templates) === null) {
      return rule;
    }
    const rest = { ...rule };
    delete rest.name;
    return rest;
  });
}

/** A copy of a template rule with an id not used by `rules`. */
export function ruleFromTemplate(
  template: AssignmentRule,
  rules: readonly AssignmentRule[],
): AssignmentRule {
  return { ...template, id: freeRuleId(rules, template.id) };
}

/** Templates that are not in `rules` yet. */
export function addableRuleTemplates(
  templates: readonly AssignmentRule[],
  rules: readonly AssignmentRule[],
): AssignmentRule[] {
  const used = new Set(rules.map((r) => r.template).filter((t) => t !== undefined));
  return templates.filter((t) => t.template === undefined || !used.has(t.template));
}

/**
 * The problems at a place: `rules[1].conditions[0].value` is under `rules[1]` and under
 * `rules[1].conditions[0]`. `exact` keeps only problems of exactly that field.
 */
export function problemsUnder<P extends { readonly field: string }>(
  problems: readonly P[],
  prefix: string,
  exact = false,
): P[] {
  return problems.filter((p) =>
    exact
      ? p.field === prefix
      : p.field === prefix || p.field.startsWith(`${prefix}.`) || p.field.startsWith(`${prefix}[`),
  );
}

/** Moves the entry at `from` by `by` places. */
export function moved<T>(list: readonly T[], from: number, by: -1 | 1): T[] {
  const to = from + by;
  if (to < 0 || to >= list.length) return [...list];
  const next = [...list];
  const [entry] = next.splice(from, 1);
  if (entry !== undefined) next.splice(to, 0, entry);
  return next;
}

/** The suggestions of one repository. */
export function suggestionsOf(
  all: readonly RepoSuggestions[],
  account: string,
  repo: string,
): readonly RuleSuggestion[] {
  return (
    all.find((r) => r.account_id === account && r.full_name.toLowerCase() === repo.toLowerCase())
      ?.suggestions ?? []
  );
}
