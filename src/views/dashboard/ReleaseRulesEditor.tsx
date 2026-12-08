// The assignment rules of the release settings (rules 4 to 6, #1147): an ordered list, the first
// rule that matches decides. Each rule has free conditions on an issue's attributes, all or any of
// them, a target release and an effect: it assigns, or it only suggests and the person confirms
// in the release view. Templates add the common rules in one go.

import { useState } from "react";
import {
  ATTRIBUTES,
  addableRuleTemplates,
  moved,
  namedByTemplate,
  newCondition,
  newRule,
  problemsUnder,
  ruleFromTemplate,
  type AssignmentRule,
  type Attribute,
  type Combine,
  type Condition,
  type Effect,
  type RuleProblem,
  type RuleTemplateId,
  type Target,
} from "../../core/releaseSetup";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { ProblemLines } from "./releaseFields";
import { problemText } from "./ReleaseVersionEditor";

const ATTRIBUTE_TEXT: Readonly<Record<Attribute, MessageKey>> = {
  label: "releaseSetup.attrLabel",
  state: "releaseSetup.attrState",
  author: "releaseSetup.attrAuthor",
  origin: "releaseSetup.attrOrigin",
  age: "releaseSetup.attrAge",
  priority: "releaseSetup.attrPriority",
  issue_type: "releaseSetup.attrIssueType",
};

export const RULE_TEMPLATE_TEXT: Readonly<Record<RuleTemplateId, MessageKey>> = {
  follow_ups: "releaseSetup.ruleFollowUps",
  urgent: "releaseSetup.ruleUrgent",
  bugs: "releaseSetup.ruleBugs",
};

/** Priority levels offered; the core takes p0 to p9, the catalog uses p0 to p3. */
const LEVELS = [0, 1, 2, 3] as const;

/** The name a rule shows: its own, a template's in the person's language, or "Regel n". */
function ruleLabel(rule: AssignmentRule, index: number, templates: readonly AssignmentRule[]) {
  const template = namedByTemplate(rule.template, rule.name, templates);
  if (template !== null) return t(RULE_TEMPLATE_TEXT[template]);
  const name = rule.name ?? "";
  return name.trim() === "" ? t("releaseSetup.ruleUnnamed", { n: index + 1 }) : name;
}

const texts = (problems: readonly RuleProblem[]) => [...new Set(problems.map(problemText))];

/** The rule list with "Regel hinzufügen" (own or from a template) and "Standardregeln". */
export function RulesEditor({
  ids,
  rules,
  templates,
  onDefaults,
  problems,
  onEdit,
  onReset,
}: {
  readonly ids: string;
  readonly rules: readonly AssignmentRule[];
  readonly templates: readonly AssignmentRule[];
  /** The list shown is the default rules. */
  readonly onDefaults: boolean;
  readonly problems: readonly RuleProblem[];
  readonly onEdit: (rules: readonly AssignmentRule[]) => void;
  readonly onReset: () => void;
}) {
  const [adding, setAdding] = useState("");
  const addable = addableRuleTemplates(templates, rules);
  const pick = addable.some((r) => r.template === adding) ? adding : "";
  const add = () => {
    const template = addable.find((r) => r.template === pick);
    const rule = template === undefined ? newRule(rules) : ruleFromTemplate(template, rules);
    onEdit([...rules, rule]);
  };
  return (
    <div className="release-setup__panel" data-testid="release-rules">
      <fieldset className="release-steps">
        <legend className="label-dialog__field release-steps__legend">
          {t("releaseSetup.rulesLegend")}
          {onDefaults && (
            <span className="release-run__badge release-run__badge--quiet">
              {t("releaseRun.stepsDefault")}
            </span>
          )}
        </legend>
        <p className="label-dialog__hint release-setup__hint">{t("releaseSetup.rulesIntro")}</p>
        <ol className="release-steps__list release-setup__rules">
          {rules.map((rule, i) => (
            <RuleEditor
              key={rule.id}
              ids={`${ids}-rule-${String(i)}`}
              index={i}
              rule={rule}
              label={ruleLabel(rule, i, templates)}
              first={i === 0}
              last={i === rules.length - 1}
              problems={problems}
              onChange={(next) => {
                onEdit(rules.map((r, j) => (j === i ? next : r)));
              }}
              onMove={(by) => {
                onEdit(moved(rules, i, by));
              }}
              onRemove={() => {
                onEdit(rules.filter((_, j) => j !== i));
              }}
            />
          ))}
        </ol>
        <ProblemLines texts={texts(problemsUnder(problems, "rules", true))} />
        <div className="release-steps__add">
          <select
            className="input"
            aria-label={t("releaseSetup.ruleAdd")}
            value={pick}
            onChange={(event) => {
              setAdding(event.target.value);
            }}
            data-testid="release-rules-kind"
          >
            <option value="">{t("releaseSetup.ruleEmpty")}</option>
            {addable.map((r) =>
              r.template === undefined ? null : (
                <option key={r.template} value={r.template}>
                  {t(RULE_TEMPLATE_TEXT[r.template])}
                </option>
              ),
            )}
          </select>
          <Button variant="secondary" onClick={add} data-testid="release-rules-add">
            <Icon name="plus" />
            {t("releaseSetup.ruleAdd")}
          </Button>
          {!onDefaults && (
            <Button variant="secondary" onClick={onReset} data-testid="release-rules-reset">
              {t("releaseSetup.rulesReset")}
            </Button>
          )}
        </div>
      </fieldset>
    </div>
  );
}

/** One rule: on/off and name, its conditions, then what it does with which release. */
function RuleEditor({
  ids,
  index,
  rule,
  label,
  first,
  last,
  problems,
  onChange,
  onMove,
  onRemove,
}: {
  readonly ids: string;
  readonly index: number;
  readonly rule: AssignmentRule;
  readonly label: string;
  readonly first: boolean;
  readonly last: boolean;
  readonly problems: readonly RuleProblem[];
  readonly onChange: (rule: AssignmentRule) => void;
  readonly onMove: (by: -1 | 1) => void;
  readonly onRemove: () => void;
}) {
  const at = `rules[${String(index)}]`;
  const testId = `release-rule-${String(index)}`;
  const conditions = rule.conditions ?? [];
  const enabled = rule.enabled !== false;
  const setConditions = (next: readonly Condition[]) => {
    onChange({ ...rule, conditions: next });
  };
  const own = [
    ...problemsUnder(problems, `${at}.id`),
    ...problemsUnder(problems, `${at}.name`),
    ...problemsUnder(problems, `${at}.conditions`, true),
  ];
  return (
    <li
      className={`release-steps__step release-rule${enabled ? "" : " release-rule--off"}`}
      data-testid={testId}
    >
      <span className="release-steps__head">
        <input
          type="checkbox"
          className="release-rule__on"
          checked={enabled}
          aria-label={t("releaseSetup.ruleOn", { rule: label })}
          title={t("releaseSetup.ruleOn", { rule: label })}
          onChange={(event) => {
            onChange({ ...rule, enabled: event.target.checked });
          }}
          data-testid={`${testId}-on`}
        />
        <Input
          id={`${ids}-name`}
          className="release-rule__name"
          value={label}
          dir="auto"
          autoComplete="off"
          aria-label={t("releaseSetup.ruleName")}
          onChange={(event) => {
            onChange({ ...rule, name: event.target.value });
          }}
          data-testid={`${testId}-name`}
        />
        <span className="release-steps__tools">
          <button
            type="button"
            className="release-row__add"
            aria-label={t("releaseRun.up", { step: label })}
            title={t("releaseRun.up", { step: label })}
            disabled={first}
            onClick={() => {
              onMove(-1);
            }}
            data-testid={`${testId}-up`}
          >
            <Icon name="up" />
          </button>
          <button
            type="button"
            className="release-row__add"
            aria-label={t("releaseRun.down", { step: label })}
            title={t("releaseRun.down", { step: label })}
            disabled={last}
            onClick={() => {
              onMove(1);
            }}
            data-testid={`${testId}-down`}
          >
            <Icon name="down" />
          </button>
          <button
            type="button"
            className="release-row__add"
            aria-label={t("releaseRun.remove", { step: label })}
            title={t("releaseRun.remove", { step: label })}
            onClick={onRemove}
            data-testid={`${testId}-remove`}
          >
            <Icon name="remove" />
          </button>
        </span>
      </span>
      <span className="release-setup__line release-rule__sentence">
        <span>{t("releaseSetup.when")}</span>
        <select
          className="input"
          aria-label={t("releaseSetup.combine")}
          value={rule.combine ?? "all"}
          onChange={(event) => {
            onChange({ ...rule, combine: event.target.value as Combine });
          }}
          data-testid={`${testId}-combine`}
        >
          <option value="all">{t("releaseSetup.combineAll")}</option>
          <option value="any">{t("releaseSetup.combineAny")}</option>
        </select>
      </span>
      <ul className="release-rule__conditions">
        {conditions.map((condition, c) => (
          <ConditionRow
            // eslint-disable-next-line react-x/no-array-index-key -- controlled rows without state of their own
            key={c}
            index={c}
            testId={`${testId}-condition-${String(c)}`}
            condition={condition}
            problems={texts(problemsUnder(problems, `${at}.conditions[${String(c)}]`))}
            onChange={(next) => {
              setConditions(conditions.map((x, j) => (j === c ? next : x)));
            }}
            onRemove={() => {
              setConditions(conditions.filter((_, j) => j !== c));
            }}
          />
        ))}
      </ul>
      <button
        type="button"
        className="release-setup__link"
        onClick={() => {
          setConditions([...conditions, newCondition("label")]);
        }}
        data-testid={`${testId}-condition-add`}
      >
        <Icon name="plus" />
        {t("releaseSetup.conditionAdd")}
      </button>
      <span className="release-setup__line release-rule__sentence">
        <span>{t("releaseSetup.then")}</span>
        <select
          className="input"
          aria-label={t("releaseSetup.effect")}
          value={rule.effect}
          onChange={(event) => {
            onChange({ ...rule, effect: event.target.value as Effect });
          }}
          data-testid={`${testId}-effect`}
        >
          <option value="assign">{t("releaseSetup.effectAssign")}</option>
          <option value="suggest">{t("releaseSetup.effectSuggest")}</option>
        </select>
        <select
          className="input"
          aria-label={t("releaseSetup.target")}
          value={rule.target.kind}
          onChange={(event) => {
            const kind = event.target.value as Target["kind"];
            onChange({
              ...rule,
              target: kind === "named" ? { kind, title: "" } : { kind },
            });
          }}
          data-testid={`${testId}-target`}
        >
          <option value="next">{t("releaseSetup.targetNext")}</option>
          <option value="parent">{t("releaseSetup.targetParent")}</option>
          <option value="named">{t("releaseSetup.targetNamed")}</option>
        </select>
        {rule.target.kind === "named" && (
          <Input
            className="release-setup__short"
            value={rule.target.title}
            dir="ltr"
            autoComplete="off"
            spellCheck={false}
            aria-label={t("releaseSetup.targetTitle")}
            placeholder="v2.0.0"
            onChange={(event) => {
              onChange({ ...rule, target: { kind: "named", title: event.target.value } });
            }}
            data-testid={`${testId}-title`}
          />
        )}
      </span>
      <ProblemLines
        texts={texts([...own, ...problemsUnder(problems, `${at}.target`)])}
        testId={`${testId}-problem`}
      />
    </li>
  );
}

/** One condition: the attribute and the value that fits it. */
function ConditionRow({
  index,
  testId,
  condition,
  problems,
  onChange,
  onRemove,
}: {
  readonly index: number;
  readonly testId: string;
  readonly condition: Condition;
  readonly problems: readonly string[];
  readonly onChange: (condition: Condition) => void;
  readonly onRemove: () => void;
}) {
  const known = ATTRIBUTES.find((a) => a === condition.attribute.trim().toLowerCase());
  return (
    <li className="release-rule__condition" data-testid={testId}>
      <span className="release-setup__line">
        <select
          className="input"
          aria-label={t("releaseSetup.attribute")}
          value={known ?? ""}
          onChange={(event) => {
            onChange(newCondition(event.target.value as Attribute));
          }}
          data-testid={`${testId}-attribute`}
        >
          {known === undefined && <option value="">{condition.attribute}</option>}
          {ATTRIBUTES.map((a) => (
            <option key={a} value={a}>
              {t(ATTRIBUTE_TEXT[a])}
            </option>
          ))}
        </select>
        {known !== undefined && (
          <ConditionValue
            attribute={known}
            condition={condition}
            testId={testId}
            onChange={onChange}
          />
        )}
        <button
          type="button"
          className="release-row__add"
          aria-label={t("releaseSetup.conditionRemove", { n: index + 1 })}
          title={t("releaseSetup.conditionRemove", { n: index + 1 })}
          onClick={onRemove}
          data-testid={`${testId}-remove`}
        >
          <Icon name="remove" />
        </button>
      </span>
      <ProblemLines texts={problems} />
    </li>
  );
}

type Bound = "at_least" | "at_most" | "value";

function boundOf(condition: Condition): Bound {
  if (condition.value !== undefined) return "value";
  return condition.at_most !== undefined && condition.at_least === undefined
    ? "at_most"
    : "at_least";
}

/** The value controls of one attribute. */
function ConditionValue({
  attribute,
  condition,
  testId,
  onChange,
}: {
  readonly attribute: Attribute;
  readonly condition: Condition;
  readonly testId: string;
  readonly onChange: (condition: Condition) => void;
}) {
  const valueTestId = `${testId}-value`;
  switch (attribute) {
    case "label":
    case "author":
    case "issue_type":
      return (
        <Input
          className="release-setup__grow"
          value={condition.value ?? ""}
          dir="auto"
          autoComplete="off"
          spellCheck={false}
          aria-label={t("releaseSetup.valueField")}
          placeholder={t(
            attribute === "label"
              ? "releaseSetup.labelPlaceholder"
              : attribute === "author"
                ? "releaseSetup.authorPlaceholder"
                : "releaseSetup.typePlaceholder",
          )}
          onChange={(event) => {
            onChange({ attribute, value: event.target.value });
          }}
          data-testid={valueTestId}
        />
      );
    case "state":
      return (
        <select
          className="input release-setup__grow"
          aria-label={t("releaseSetup.valueField")}
          value={condition.value ?? "open"}
          onChange={(event) => {
            onChange({ attribute, value: event.target.value });
          }}
          data-testid={valueTestId}
        >
          <option value="open">{t("releaseSetup.stateOpen")}</option>
          <option value="closed">{t("releaseSetup.stateClosed")}</option>
        </select>
      );
    case "origin":
      return (
        <select
          className="input release-setup__grow"
          aria-label={t("releaseSetup.valueField")}
          value={condition.value ?? "follow_up_in_release"}
          onChange={(event) => {
            onChange({ attribute, value: event.target.value });
          }}
          data-testid={valueTestId}
        >
          <option value="follow_up">{t("releaseSetup.originFollowUp")}</option>
          <option value="follow_up_in_release">{t("releaseSetup.originFollowUpInRelease")}</option>
        </select>
      );
    case "age": {
      const bound = boundOf(condition) === "at_most" ? "at_most" : "at_least";
      const days = condition[bound] ?? 0;
      return (
        <>
          <select
            className="input"
            aria-label={t("releaseSetup.bound")}
            value={bound}
            onChange={(event) => {
              onChange({ attribute, [event.target.value]: days });
            }}
            data-testid={`${testId}-bound`}
          >
            <option value="at_least">{t("releaseSetup.atLeast")}</option>
            <option value="at_most">{t("releaseSetup.atMost")}</option>
          </select>
          <label className="release-setup__inline">
            <Input
              type="number"
              className="release-setup__number"
              min={0}
              max={36500}
              value={days}
              aria-label={t("releaseSetup.days")}
              onChange={(event) => {
                onChange({ attribute, [bound]: Math.max(0, Number(event.target.value) || 0) });
              }}
              data-testid={valueTestId}
            />
            <span aria-hidden="true">{t("releaseSetup.days")}</span>
          </label>
        </>
      );
    }
    case "priority": {
      const bound = boundOf(condition);
      const level =
        bound === "value"
          ? Number((condition.value ?? "p0").replace(/^p/i, "")) || 0
          : (condition[bound] ?? 0);
      const write = (b: Bound, n: number) => {
        onChange(b === "value" ? { attribute, value: `p${String(n)}` } : { attribute, [b]: n });
      };
      return (
        <>
          <select
            className="input"
            aria-label={t("releaseSetup.bound")}
            value={bound}
            onChange={(event) => {
              write(event.target.value as Bound, level);
            }}
            data-testid={`${testId}-bound`}
          >
            <option value="value">{t("releaseSetup.prioExact")}</option>
            <option value="at_most">{t("releaseSetup.prioAtMost")}</option>
            <option value="at_least">{t("releaseSetup.prioAtLeast")}</option>
          </select>
          <select
            className="input"
            aria-label={t("releaseSetup.valueField")}
            value={level}
            onChange={(event) => {
              write(bound, Number(event.target.value));
            }}
            data-testid={valueTestId}
          >
            {LEVELS.map((n) => (
              <option key={n} value={n}>
                {`p${String(n)}`}
              </option>
            ))}
          </select>
        </>
      );
    }
  }
}
