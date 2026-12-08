// The release settings beyond the steps in the browser demo (release management rules 4 to 8 and
// 14, #1147): the version logic, the assignment rules, the ready-made setups and two waiting
// suggestions in the first repository, so "Übernehmen" and "Ablehnen" can be tried. The setups,
// schemes and rule templates are the core's own (`releaseTemplates.json`, kept equal by a test in
// `release_templates`). No process, no network.

import type { ReleaseStep } from "../../core/releaseRun";
import type {
  AssignmentRule,
  ReleaseTemplates,
  RuleProblem,
  RuleSuggestion,
  VersionConfig,
  VersionProblem,
} from "../../core/releaseSetup";
import type { ReleaseReport } from "../../core/types";
import { readModel, releaseReport } from "./data";
import { releaseHandlers } from "./release";
import core from "./releaseTemplates.json";

type Args = Readonly<Record<string, unknown>>;

const str = (args: Args, key: string): string => {
  const value = args[key];
  return typeof value === "string" ? value : "";
};
const keyOf = (args: Args) => `${str(args, "account")}/${str(args, "repo")}`;

/** The core's setups, version schemes and rule templates. */
const DEMO_TEMPLATES = core.templates as ReleaseTemplates;

/** The plain setup holds the core's defaults: SemVer, follow-ups and urgent issues. */
const PLAIN = DEMO_TEMPLATES.setups.find((s) => s.id === "tag_and_release");
if (PLAIN === undefined) throw new Error("the core has no plain setup");
const DEFAULT_VERSION: VersionConfig = PLAIN.version;
const DEFAULT_RULES: readonly AssignmentRule[] = PLAIN.rules;
const BUGS = DEMO_TEMPLATES.rules.find((r) => r.template === "bugs");

const versionOf = new Map<string, VersionConfig>();
const rulesOf = new Map<string, readonly AssignmentRule[]>();
/** Per repo: issues whose suggestion was taken over or declined. */
const answered = new Map<string, Set<number>>();

/** The problems the core would find in the demo's terms: empty fields and a calendar year. */
function versionProblems(config: VersionConfig): VersionProblem[] {
  const { scheme } = config;
  const problems: VersionProblem[] = [];
  if (scheme.kind === "calendar" || scheme.kind === "pattern") {
    const pattern = scheme.pattern.trim();
    if (pattern === "") {
      problems.push({ field: "scheme.pattern", code: "empty", message: "the pattern is empty" });
    } else if (scheme.kind === "calendar" && !pattern.includes("YY")) {
      problems.push({ field: "scheme.pattern", code: "no_year", message: "needs YYYY or YY" });
    } else if (scheme.kind === "pattern" && !/\{(major|minor|patch|n)\}/.test(pattern)) {
      problems.push({ field: "scheme.pattern", code: "no_field", message: "needs a field" });
    }
  }
  if (scheme.kind === "script" && scheme.command.trim() === "") {
    problems.push({ field: "scheme.command", code: "empty", message: "the command is empty" });
  }
  (config.raises ?? []).forEach((raise, i) => {
    if (raise.name.trim() === "") {
      problems.push({ field: `raises[${String(i)}].name`, code: "empty", message: "empty" });
    }
  });
  const prefix = config.tag_prefix ?? "";
  if (/\s/.test(prefix) || /\d$/.test(prefix) || /^[-./]/.test(prefix)) {
    problems.push({ field: "tag_prefix", code: "invalid", message: "not a tag prefix" });
  }
  return problems;
}

/** The tag prefix of the demo repository `key` (`account/repo`); empty without one. */
export function demoTagPrefix(key: string): string {
  return versionOf.get(key)?.tag_prefix ?? "";
}

/** Empty ids, names or values and duplicate ids, like `assignment::validate`. */
function ruleProblems(rules: readonly AssignmentRule[]): RuleProblem[] {
  const seen = new Set<string>();
  return rules.flatMap((rule, i) => {
    const at = `rules[${String(i)}]`;
    const found: RuleProblem[] = [];
    const id = rule.id.trim().toLowerCase();
    if (seen.has(id)) found.push({ field: `${at}.id`, code: "duplicate", message: "duplicate" });
    seen.add(id);
    (rule.conditions ?? []).forEach((c, j) => {
      const field = `${at}.conditions[${String(j)}].value`;
      if (c.value?.trim() === "") {
        found.push({ field, code: "missing_value", message: "the value is empty" });
      }
    });
    if (rule.target.kind === "named" && rule.target.title.trim() === "") {
      found.push({ field: `${at}.target.title`, code: "empty", message: "the title is empty" });
    }
    return found;
  });
}

function stepProblems(steps: readonly ReleaseStep[]) {
  return steps.flatMap((step, i) =>
    step.kind === "command" && step.command.trim() === ""
      ? [{ step: i, field: "command", code: "empty", message: "the command is empty" }]
      : step.kind === "command" && step.name.trim() === ""
        ? [{ step: i, field: "name", code: "empty", message: "the step needs a name" }]
        : [],
  );
}

function setVersion(args: Args) {
  const config = args["config"] as VersionConfig | null;
  if (config === null) {
    versionOf.delete(keyOf(args));
    return { outcome: "saved", config: DEFAULT_VERSION };
  }
  const problems = versionProblems(config);
  if (problems.length > 0) return { outcome: "invalid", problems };
  versionOf.set(keyOf(args), config);
  return { outcome: "saved", config };
}

function rules(args: Args) {
  const own = rulesOf.get(keyOf(args));
  return { rules: own ?? DEFAULT_RULES, defaults: own === undefined };
}

function setRules(args: Args) {
  const list = args["rules"] as readonly AssignmentRule[] | null;
  if (list === null) {
    rulesOf.delete(keyOf(args));
    return { outcome: "saved", rules: DEFAULT_RULES, warnings: [] };
  }
  const problems = ruleProblems(list);
  if (problems.length > 0) return { outcome: "invalid", problems };
  rulesOf.set(keyOf(args), list);
  return { outcome: "saved", rules: list, warnings: [] };
}

/** The first repository's two open issues that the bug rule would suggest for v1.4.0. */
function suggestions() {
  const report = (releaseHandlers["release_status"]?.({}) ?? releaseReport()) as ReleaseReport;
  const first = report.repos[0];
  if (first === undefined) return [];
  const key = `${first.account_id}/${first.full_name}`;
  const done = answered.get(key) ?? new Set<number>();
  const planned = [first.release.items, ...(first.release.releases ?? []).map((r) => r.items)];
  const inRelease = new Set(planned.flat().map((i) => i.number));
  const repo = readModel().repos.find((r) => `${r.account_id}/${r.full_name}` === key);
  const list: RuleSuggestion[] = (repo?.issues ?? [])
    .filter((i) => i.readiness !== "ready" && !inRelease.has(i.number) && !done.has(i.number))
    .slice(0, 2)
    .map((issue) => ({
      issue: issue.number,
      title: issue.title,
      html_url: issue.html_url,
      place: { kind: "next" },
      release: "v1.4.0",
      rule: "bugs",
      ...(BUGS?.name === undefined ? {} : { rule_name: BUGS.name }),
      template: "bugs",
      since: "2026-11-18T09:30:00Z",
    }));
  return list.length === 0
    ? []
    : [{ account_id: first.account_id, full_name: first.full_name, suggestions: list }];
}

function approve(args: Args) {
  const key = keyOf(args);
  const issue = typeof args["issue"] === "number" ? args["issue"] : 0;
  answered.set(key, (answered.get(key) ?? new Set<number>()).add(issue));
  releaseHandlers["release_assign"]?.({
    account: str(args, "account"),
    repo: str(args, "repo"),
    numbers: [issue],
    to: { kind: "next" },
  });
  return { release: "v1.4.0" };
}

function dismiss(args: Args) {
  const key = keyOf(args);
  const issue = typeof args["issue"] === "number" ? args["issue"] : 0;
  answered.set(key, (answered.get(key) ?? new Set<number>()).add(issue));
  return null;
}

export const releaseSetupHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  version_config: (args) => versionOf.get(keyOf(args)) ?? DEFAULT_VERSION,
  version_config_validate: (args) => versionProblems(args["config"] as VersionConfig),
  set_version_config: setVersion,
  // The demo's releases are tagged `v1.3.0`, `v1.4.0`: the settings offer `v`.
  version_tag_prefix_suggestion: () => "v",
  release_rules: rules,
  release_rules_validate: (args) => ruleProblems(args["rules"] as readonly AssignmentRule[]),
  release_rule_templates: () => DEMO_TEMPLATES.rules,
  set_release_rules: setRules,
  release_steps_validate: (args) => stepProblems(args["steps"] as readonly ReleaseStep[]),
  release_suggestions: suggestions,
  release_suggestion_approve: approve,
  release_suggestion_dismiss: dismiss,
  release_templates: () => DEMO_TEMPLATES,
};
