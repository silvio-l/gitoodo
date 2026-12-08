// Per-repo dispatcher policy (#569) in the repository settings (#926): own score weights (else
// the default ones) and extra checks that must be green before the dispatcher merges. Both parts
// share one command; each save reads the other part fresh, so neither turns the other back. Every
// change saves at once (#935): switches and pickers on change, numbers after a pause, the list of
// checks when it is left. Typed text also saves when the view goes or the app quits (#1346).

import { useEffect, useMemo, useState } from "react";
import { repoPolicy, setRepoPolicy, type RepoPolicy, type ScoreWeights } from "../../core/api";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { Picker } from "../../ui/Picker";
import { useCandidates } from "../../state/candidates";
import { listLines, sameList } from "./autoSave";
import { Switch } from "./GeneralPages";
import { SaveStatus, useInstantSave, useTextCommit, type InstantSave } from "./SaveStatus";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly saved: RepoPolicy };

type NumberKey = Exclude<keyof ScoreWeights, "boost_label">;
const NUMBER_KEYS: readonly NumberKey[] = [
  "p0",
  "p1",
  "p2",
  "p3",
  "age_per_hour",
  "boost",
  "release_bonus",
  "release_due_days",
  "release_far_percent",
];

/** Highest points a priority, the boost or the release bonus may add; as `ScoreWeights::MAX_POINTS`. */
const MAX_POINTS = 10_000;
/** Highest points per hour of age; as `ScoreWeights::MAX_PER_HOUR`. */
const MAX_PER_HOUR = 1_000;
/** Longest window before a release's due date; as `ScoreWeights::MAX_DUE_DAYS` (#1850). */
const MAX_DUE_DAYS = 365;

/** The allowed range of one weight (#1349): never negative, never beyond what drowns the rest. */
export function weightRange(key: NumberKey): { readonly min: number; readonly max: number } {
  switch (key) {
    case "age_per_hour":
      return { min: 0, max: MAX_PER_HOUR };
    case "release_due_days":
      return { min: 1, max: MAX_DUE_DAYS };
    case "release_far_percent":
      return { min: 0, max: 100 };
    default:
      return { min: 0, max: MAX_POINTS };
  }
}

/** A whole number as typed, or `null` when it is none (blank, a fraction, letters). */
export function wholeNumber(text: string): number | null {
  const trimmed = text.trim();
  if (!/^-?\d{1,9}$/u.test(trimmed)) return null;
  return Number.parseInt(trimmed, 10);
}

/** The weight as typed when it is a whole number within the range of `key`, else `null`. */
export function weightValue(key: NumberKey, text: string): number | null {
  const parsed = wholeNumber(text);
  const { min, max } = weightRange(key);
  if (parsed === null || parsed < min || parsed > max) return null;
  return parsed;
}

function usePolicy(account: string, repo: string) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  useEffect(() => {
    let live = true;
    repoPolicy(account, repo).then(
      (policy) => {
        if (live) setLoaded({ state: "ready", saved: policy });
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo]);
  return [loaded, setLoaded] as const;
}

function LoadState({ loaded, testId }: { readonly loaded: Loaded; readonly testId: string }) {
  if (loaded.state === "loading") {
    return (
      <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
        {t("repoDetail.optionsLoading")}
      </p>
    );
  }
  return <ErrorBar message={t("repoDetail.policyFailed")} testId={`${testId}-load-error`} />;
}

/** Saves one part of the policy; the other part is read fresh first. */
function savePolicy(
  save: InstantSave,
  key: string,
  account: string,
  repo: string,
  patch: (fresh: RepoPolicy) => { score: ScoreWeights | null; checks: readonly string[] },
  stored: (policy: RepoPolicy) => void,
) {
  save.run(key, async () => {
    const fresh = await repoPolicy(account, repo);
    const { score, checks } = patch(fresh);
    stored(await setRepoPolicy(account, repo, score, [...checks]));
  });
}

/** The dispatcher order of this repo: the default weights, or its own. */
export function RepoScorePanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = usePolicy(account, repo);
  const save = useInstantSave();
  const scope = useMemo(() => [{ account, repo }], [account, repo]);
  const labels = useCandidates(scope, "labels");
  if (loaded.state !== "ready") return <LoadState loaded={loaded} testId={testId} />;
  const saved = loaded.saved;
  const own = saved.score !== null;
  const shown = saved.score ?? saved.global_score;
  const store = (score: ScoreWeights | null) => {
    // Shown at once; the stored reply replaces it.
    setLoaded({ state: "ready", saved: { ...saved, score } });
    savePolicy(
      save,
      "score",
      account,
      repo,
      (fresh) => ({ score, checks: fresh.required_checks }),
      (policy) => {
        setLoaded({ state: "ready", saved: policy });
      },
    );
  };
  return (
    <div className="repo-options" data-testid={testId}>
      <Switch
        testId={`${testId}-score-own`}
        label={t("repoDetail.scoreOwnLabel")}
        hint={t(own ? "repoSettings.scoreOwnOn" : "repoDetail.scoreOwnHint")}
        checked={own}
        disabled={false}
        onChange={(on) => {
          store(on ? shown : null);
        }}
      />
      {own && (
        <div className="settings-labels wizard-field" data-testid={`${testId}-score`}>
          <p className="wizard-hint" data-testid={`${testId}-score-intro`}>
            {t("repoSettings.weightIntro")}
          </p>
          {NUMBER_KEYS.map((key) => (
            <WeightField
              key={key}
              id={`${testId}-score-${key}-input`}
              weight={key}
              label={t(`repoDetail.score_${key}`)}
              value={shown[key]}
              onValue={(value) => {
                store({ ...shown, [key]: value });
              }}
            />
          ))}
          <div className="wizard-label">
            <label htmlFor={`${testId}-score-boost-label-input`}>
              {t("repoDetail.score_boost_label")}
            </label>
            <Picker
              id={`${testId}-score-boost-label-input`}
              testId={`${testId}-score-boost-label`}
              look="label"
              values={shown.boost_label.trim() === "" ? [] : [shown.boost_label]}
              options={labels.options}
              loading={labels.loading}
              failed={labels.failed}
              placeholder={t("picker.placeholderLabels")}
              onChange={(next) => {
                store({ ...shown, boost_label: next[0] ?? "" });
              }}
            />
          </div>
        </div>
      )}
      <SaveStatus state={save.state} onRetry={save.retry} testId={testId} />
    </div>
  );
}

/**
 * One weight: saves after a pause in typing; anything but a whole number within its range is
 * refused here with the range named, and the hint says what the weight adds and in which unit.
 */
function WeightField({
  id,
  weight,
  label,
  value,
  onValue,
}: {
  readonly id: string;
  readonly weight: NumberKey;
  readonly label: string;
  readonly value: number;
  readonly onValue: (value: number) => void;
}) {
  const [invalid, setInvalid] = useState(false);
  const range = weightRange(weight);
  const field = useTextCommit({
    stored: String(value),
    onCommit: (text) => {
      const parsed = weightValue(weight, text);
      if (parsed === null) {
        setInvalid(true);
        return "refused";
      }
      setInvalid(false);
      if (parsed === value) return "unchanged";
      onValue(parsed);
      return "saved";
    },
  });
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  return (
    <div className="wizard-label">
      <label htmlFor={id}>{label}</label>
      <Input
        id={id}
        type="text"
        inputMode="numeric"
        value={field.value}
        aria-invalid={invalid}
        aria-describedby={invalid ? `${hintId} ${errorId}` : hintId}
        onChange={(event) => {
          setInvalid(false);
          field.onChange(event.target.value);
        }}
        onBlur={field.onBlur}
        onKeyDown={field.onKeyDown}
        data-testid={id}
      />
      <span className="wizard-hint" id={hintId} data-testid={hintId}>
        {t(`repoSettings.weightHint_${weight}`)}{" "}
        {t("repoSettings.weightRange", { min: String(range.min), max: String(range.max) })}
      </span>
      {invalid && (
        <span className="dispatcher-error" id={errorId} role="alert" data-testid={errorId}>
          {t("repoSettings.weightInvalid", { min: String(range.min), max: String(range.max) })}
        </span>
      )}
    </div>
  );
}

/** Extra checks that must be green before the dispatcher merges in this repo. */
export function RepoChecksPanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = usePolicy(account, repo);
  const save = useInstantSave();
  const stored = loaded.state === "ready" ? loaded.saved.required_checks : [];
  // Saves on leaving the field, when the view goes and before the app quits (#1346); not after a
  // pause, where the stored list would drop the new line just started.
  const field = useTextCommit({
    stored: stored.join("\n"),
    delay: null,
    multiline: true,
    onCommit: (text) => {
      const checks = listLines(text);
      if (sameList(checks, stored)) return "unchanged";
      savePolicy(
        save,
        "checks",
        account,
        repo,
        (fresh) => ({ score: fresh.score, checks }),
        (policy) => {
          setLoaded({ state: "ready", saved: policy });
        },
      );
      return "saved";
    },
  });
  if (loaded.state !== "ready") return <LoadState loaded={loaded} testId={testId} />;
  return (
    <div className="repo-options" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <label className="wizard-label" htmlFor={`${testId}-checks-input`}>
          {t("repoDetail.checksLabel")}
        </label>
        <textarea
          id={`${testId}-checks-input`}
          className="input input--mono repo-detail__folders"
          rows={3}
          spellCheck={false}
          value={field.value}
          aria-describedby={`${testId}-checks-hint`}
          onChange={(event) => {
            field.onChange(event.target.value);
          }}
          onBlur={field.onBlur}
          data-testid={`${testId}-checks-input`}
        />
        <span className="wizard-hint" id={`${testId}-checks-hint`}>
          {t("repoDetail.checksHint")}
        </span>
      </div>
      <SaveStatus
        state={save.state}
        onRetry={save.retry}
        testId={testId}
        message={t("repoDetail.policyFailed")}
      />
    </div>
  );
}
