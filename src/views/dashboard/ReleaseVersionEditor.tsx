// The version logic of the release settings (rules 7 and 8, #1147): the scheme with its pattern
// or script, the examples to start from, and for schemes that count by the issues' types which
// labels and types raise which part.

import {
  PARTS,
  PRESETS,
  SCHEME_KINDS,
  patternExamples,
  problemsUnder,
  schemeOf,
  usesRaises,
  type Part,
  type Preset,
  type Raise,
  type RaiseSource,
  type Scheme,
  type SchemeKind,
  type VersionConfig,
  type VersionProblem,
} from "../../core/releaseSetup";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { ProblemLines, TextField } from "./releaseFields";

const SCHEME_TEXT: Readonly<Record<SchemeKind, MessageKey>> = {
  semver: "releaseSetup.schemeSemver",
  calendar: "releaseSetup.schemeCalendar",
  build: "releaseSetup.schemeBuild",
  pattern: "releaseSetup.schemePattern",
  script: "releaseSetup.schemeScript",
};

const SCHEME_HINT: Readonly<Record<SchemeKind, MessageKey>> = {
  semver: "releaseSetup.schemeSemverHint",
  calendar: "releaseSetup.schemeCalendarHint",
  build: "releaseSetup.schemeBuildHint",
  pattern: "releaseSetup.schemePatternHint",
  script: "releaseSetup.schemeScriptHint",
};

const PRESET_TEXT: Readonly<Record<Preset, MessageKey>> = {
  plain: "releaseSetup.presetPlain",
  prefixed: "releaseSetup.presetPrefixed",
  issue_types: "releaseSetup.presetIssueTypes",
};

const PART_TEXT: Readonly<Record<Part, MessageKey>> = {
  patch: "releaseSetup.partPatch",
  minor: "releaseSetup.partMinor",
  major: "releaseSetup.partMajor",
};

const PROBLEM_TEXT: Readonly<Record<string, MessageKey>> = {
  empty: "releaseSetup.problemEmpty",
  missing_value: "releaseSetup.problemEmpty",
  too_long: "releaseSetup.problemTooLong",
  too_many: "releaseSetup.problemTooMany",
  duplicate: "releaseSetup.problemDuplicate",
  invalid: "releaseSetup.problemInvalid",
  invalid_value: "releaseSetup.problemInvalid",
  unknown_field: "releaseSetup.problemPatternField",
  no_year: "releaseSetup.problemPatternNoYear",
  counter_last: "releaseSetup.problemPatternCounter",
  no_field: "releaseSetup.problemPatternNoField",
};

/** A problem of the version logic or a rule in the person's language. */
export function problemText(problem: { readonly code: string; readonly field: string }): string {
  const key = PROBLEM_TEXT[problem.code];
  if (key !== undefined) return t(key);
  return problem.field.endsWith("pattern")
    ? t("releaseSetup.problemPattern")
    : t("releaseSetup.problemInvalid");
}

const texts = (problems: readonly VersionProblem[]) => [...new Set(problems.map(problemText))];

/** The version logic: scheme, pattern or command, and what raises which part. */
export function VersionEditor({
  ids,
  value,
  schemes,
  problems,
  prefixSuggestion = null,
  onChange,
}: {
  readonly ids: string;
  readonly value: VersionConfig;
  readonly schemes: readonly Scheme[];
  readonly problems: readonly VersionProblem[];
  /** The prefix most of the repository's tags have; offered, never taken over by itself. */
  readonly prefixSuggestion?: string | null;
  readonly onChange: (value: VersionConfig) => void;
}) {
  const { scheme } = value;
  const raises = value.raises ?? [];
  const setScheme = (next: Scheme) => {
    onChange({ ...value, scheme: next });
  };
  const setRaises = (next: readonly Raise[]) => {
    onChange({ ...value, raises: next });
  };
  const examples = patternExamples(scheme.kind, schemes);
  return (
    <div className="release-setup__panel" data-testid="release-version">
      <label className="label-dialog__field" htmlFor={`${ids}-scheme`}>
        {t("releaseSetup.scheme")}
      </label>
      <select
        id={`${ids}-scheme`}
        className="input release-setup__select"
        value={scheme.kind}
        aria-describedby={`${ids}-scheme-hint`}
        onChange={(event) => {
          setScheme(schemeOf(event.target.value as SchemeKind, scheme, schemes));
        }}
        data-testid="release-version-scheme"
      >
        {SCHEME_KINDS.map((kind) => (
          <option key={kind} value={kind}>
            {t(SCHEME_TEXT[kind])}
          </option>
        ))}
      </select>
      <p className="label-dialog__hint release-setup__hint" id={`${ids}-scheme-hint`}>
        {t(SCHEME_HINT[scheme.kind])}
      </p>
      {(scheme.kind === "calendar" || scheme.kind === "pattern") && (
        <>
          <TextField
            id={`${ids}-pattern`}
            label={t("releaseSetup.patternField")}
            value={scheme.pattern}
            code
            onChange={(pattern) => {
              setScheme({ kind: scheme.kind, pattern });
            }}
            testId="release-version-pattern"
          />
          {examples.length > 0 && (
            <div
              className="release-setup__chips"
              role="group"
              aria-label={t("releaseSetup.examples")}
            >
              {examples.map((example) => (
                <button
                  key={example}
                  type="button"
                  className="release-setup__chip"
                  aria-pressed={example === scheme.pattern.trim()}
                  onClick={() => {
                    setScheme({ kind: scheme.kind, pattern: example });
                  }}
                  data-testid={`release-version-example-${example}`}
                >
                  <bdi dir="ltr">{example}</bdi>
                </button>
              ))}
            </div>
          )}
        </>
      )}
      {scheme.kind === "script" && (
        <TextField
          id={`${ids}-command`}
          label={t("releaseSetup.commandField")}
          value={scheme.command}
          code
          onChange={(command) => {
            setScheme({ kind: "script", command });
          }}
          testId="release-version-command"
        />
      )}
      <ProblemLines texts={texts(problemsUnder(problems, "scheme"))} />
      <div className="release-setup__panel release-setup__tag-prefix">
        <TextField
          id={`${ids}-tag-prefix`}
          label={t("releaseSetup.tagPrefixField")}
          hint={t("releaseSetup.tagPrefixHint")}
          value={value.tag_prefix ?? ""}
          code
          onChange={(tag_prefix) => {
            onChange({ ...value, tag_prefix });
          }}
          testId="release-version-tag-prefix"
        />
        {prefixSuggestion !== null && prefixSuggestion !== (value.tag_prefix ?? "") && (
          <div className="release-setup__row" data-testid="release-version-tag-prefix-suggestion">
            <p className="label-dialog__hint release-setup__hint">
              {t("releaseSetup.tagPrefixSuggestion", { prefix: prefixSuggestion })}
            </p>
            <Button
              variant="secondary"
              onClick={() => {
                onChange({ ...value, tag_prefix: prefixSuggestion });
              }}
              data-testid="release-version-tag-prefix-use"
            >
              {t("releaseSetup.tagPrefixUse", { prefix: prefixSuggestion })}
            </Button>
          </div>
        )}
        <ProblemLines texts={texts(problemsUnder(problems, "tag_prefix", true))} />
      </div>
      {usesRaises(scheme) && (
        <fieldset className="release-setup__group" data-testid="release-version-raises">
          <legend className="label-dialog__field">{t("releaseSetup.raisesLegend")}</legend>
          {scheme.kind === "script" && (
            <p className="label-dialog__hint release-setup__hint">
              {t("releaseSetup.raisesScriptHint")}
            </p>
          )}
          {PRESETS.map((preset) => (
            <label key={preset} className="label-dialog__label label-dialog__check">
              <input
                type="checkbox"
                checked={value.presets.includes(preset)}
                onChange={(event) => {
                  const presets = event.target.checked
                    ? PRESETS.filter((p) => p === preset || value.presets.includes(p))
                    : value.presets.filter((p) => p !== preset);
                  onChange({ ...value, presets });
                }}
                data-testid={`release-version-preset-${preset}`}
              />
              <span>{t(PRESET_TEXT[preset])}</span>
            </label>
          ))}
          {raises.length > 0 && (
            <ul className="release-setup__raises" aria-label={t("releaseSetup.raisesOwn")}>
              {raises.map((raise, i) => (
                <RaiseRow
                  // eslint-disable-next-line react-x/no-array-index-key -- controlled rows without state of their own
                  key={i}
                  ids={`${ids}-raise-${String(i)}`}
                  index={i}
                  raise={raise}
                  problems={texts(problemsUnder(problems, `raises[${String(i)}]`))}
                  onChange={(next) => {
                    setRaises(raises.map((r, j) => (j === i ? next : r)));
                  }}
                  onRemove={() => {
                    setRaises(raises.filter((_, j) => j !== i));
                  }}
                />
              ))}
            </ul>
          )}
          <ProblemLines texts={texts(problemsUnder(problems, "raises", true))} />
          <div className="release-setup__row">
            <Button
              variant="secondary"
              onClick={() => {
                setRaises([...raises, { source: "label", name: "", part: "minor" }]);
              }}
              data-testid="release-version-raise-add"
            >
              <Icon name="plus" />
              {t("releaseSetup.raiseAdd")}
            </Button>
            <label className="release-setup__inline">
              <span>{t("releaseSetup.defaultPart")}</span>
              <select
                className="input"
                value={value.default_part}
                onChange={(event) => {
                  onChange({ ...value, default_part: event.target.value as Part });
                }}
                data-testid="release-version-default"
              >
                {PARTS.map((part) => (
                  <option key={part} value={part}>
                    {t(PART_TEXT[part])}
                  </option>
                ))}
              </select>
            </label>
          </div>
        </fieldset>
      )}
    </div>
  );
}

/** One own raise: label or type, its name and the part it raises. */
function RaiseRow({
  ids,
  index,
  raise,
  problems,
  onChange,
  onRemove,
}: {
  readonly ids: string;
  readonly index: number;
  readonly raise: Raise;
  readonly problems: readonly string[];
  readonly onChange: (raise: Raise) => void;
  readonly onRemove: () => void;
}) {
  const testId = `release-version-raise-${String(index)}`;
  const name = raise.name.trim() === "" ? String(index + 1) : raise.name;
  return (
    <li className="release-setup__raise" data-testid={testId}>
      <span className="release-setup__line">
        <select
          className="input"
          aria-label={t("releaseSetup.raiseSource")}
          value={raise.source}
          onChange={(event) => {
            onChange({ ...raise, source: event.target.value as RaiseSource });
          }}
          data-testid={`${testId}-source`}
        >
          <option value="label">{t("releaseSetup.sourceLabel")}</option>
          <option value="type">{t("releaseSetup.sourceType")}</option>
        </select>
        <Input
          id={`${ids}-name`}
          className="release-setup__grow"
          value={raise.name}
          dir="auto"
          autoComplete="off"
          spellCheck={false}
          aria-label={t("releaseSetup.raiseName")}
          placeholder={
            raise.source === "label"
              ? t("releaseSetup.labelPlaceholder")
              : t("releaseSetup.typePlaceholder")
          }
          onChange={(event) => {
            onChange({ ...raise, name: event.target.value });
          }}
          data-testid={`${testId}-name`}
        />
        <select
          className="input"
          aria-label={t("releaseSetup.raisePart")}
          value={raise.part}
          onChange={(event) => {
            onChange({ ...raise, part: event.target.value as Part });
          }}
          data-testid={`${testId}-part`}
        >
          {PARTS.map((part) => (
            <option key={part} value={part}>
              {t(PART_TEXT[part])}
            </option>
          ))}
        </select>
        <button
          type="button"
          className="release-row__add"
          aria-label={t("releaseSetup.raiseRemove", { name })}
          title={t("releaseSetup.raiseRemove", { name })}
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
