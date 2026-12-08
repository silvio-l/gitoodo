// The steps of the release settings (rules 9, 10): the list that runs when a release completes,
// with add, remove, reorder, edit and back to the defaults. Built-in steps are in the list once,
// commands any number of times.

import { useRef, useState } from "react";
import {
  addableKinds,
  newStep,
  stepIrreversible,
  type ReleaseStep,
  type ReleaseStepKind,
  type StepProblem,
} from "../../core/releaseRun";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { KIND_TEXT, PROBLEM_TEXT, stepName } from "./ReleaseRunDialogs";
import { ProblemLines, TextField } from "./releaseFields";

/** One step in the editor; `id` keeps its fields with it while the steps move. */
export interface StepRow {
  readonly id: number;
  readonly step: ReleaseStep;
}

let lastRowId = 0;
export function rowOf(step: ReleaseStep): StepRow {
  lastRowId += 1;
  return { id: lastRowId, step };
}

/** The problems of step `index` (or the whole list with `null`) in the person's language. */
function problemsOf(problems: readonly StepProblem[], index: number | null): string[] {
  return problems
    .filter((p) => p.step === index)
    .map((p) => {
      const key = PROBLEM_TEXT[p.code];
      const text = key === undefined ? p.message : t(key);
      const field = FIELD_TEXT[p.field];
      return field === undefined ? text : `${t(field)}: ${text}`;
    });
}

/** The field a problem names, so "darf nicht leer sein" says which one. */
const FIELD_TEXT: Readonly<Record<string, MessageKey | undefined>> = {
  name: "releaseRun.nameField",
  command: "releaseRun.commandField",
  timeout_secs: "releaseRun.timeoutField",
  changelog: "releaseRun.changelogField",
  message: "releaseRun.messageField",
};

/** One step in the editor: its name, its fields, move and remove on the row. */
function StepEditor({
  ids,
  index,
  step,
  first,
  last,
  problems,
  onChange,
  onMove,
  onRemove,
}: {
  readonly ids: string;
  readonly index: number;
  readonly step: ReleaseStep;
  readonly first: boolean;
  readonly last: boolean;
  readonly problems: readonly string[];
  readonly onChange: (step: ReleaseStep) => void;
  readonly onMove: (by: -1 | 1) => void;
  readonly onRemove: () => void;
}) {
  const name = stepName(step);
  const testId = `release-settings-step-${String(index)}`;
  return (
    <li className="release-steps__step" data-testid={testId}>
      <span className="release-steps__head">
        <span className="release-steps__name">
          <bdi>{name}</bdi>
        </span>
        {stepIrreversible(step) && (
          <span className="release-run__badge">{t("releaseRun.irreversible")}</span>
        )}
        <span className="release-steps__tools">
          <button
            type="button"
            className="release-row__add"
            aria-label={t("releaseRun.up", { step: name })}
            title={t("releaseRun.up", { step: name })}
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
            aria-label={t("releaseRun.down", { step: name })}
            title={t("releaseRun.down", { step: name })}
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
            aria-label={t("releaseRun.remove", { step: name })}
            title={t("releaseRun.remove", { step: name })}
            onClick={onRemove}
            data-testid={`${testId}-remove`}
          >
            <Icon name="remove" />
          </button>
        </span>
      </span>
      {step.kind === "notes" && (
        <TextField
          id={`${ids}-changelog`}
          label={t("releaseRun.changelogField")}
          hint={t("releaseRun.changelogHint")}
          value={step.changelog ?? ""}
          onChange={(value) => {
            onChange(value.trim() === "" ? { kind: "notes" } : { kind: "notes", changelog: value });
          }}
          testId={`${testId}-changelog`}
        />
      )}
      {step.kind === "create_tag" && (
        <TextField
          id={`${ids}-message`}
          label={t("releaseRun.messageField")}
          hint={t("releaseRun.messageHint", { version: "{version}" })}
          value={step.message ?? ""}
          onChange={(value) => {
            onChange(
              value.trim() === "" ? { kind: "create_tag" } : { kind: "create_tag", message: value },
            );
          }}
          testId={`${testId}-message`}
        />
      )}
      {step.kind === "create_release" && (
        <label className="label-dialog__label label-dialog__check">
          <input
            type="checkbox"
            checked={step.draft}
            onChange={(event) => {
              onChange({ kind: "create_release", draft: event.target.checked });
            }}
            data-testid={`${testId}-draft`}
          />
          <span>{t("releaseRun.draftField")}</span>
        </label>
      )}
      {step.kind === "command" && (
        <>
          <TextField
            id={`${ids}-name`}
            label={t("releaseRun.nameField")}
            value={step.name}
            onChange={(value) => {
              onChange({ ...step, name: value });
            }}
            testId={`${testId}-name`}
          />
          <TextField
            id={`${ids}-command`}
            label={t("releaseRun.commandField")}
            hint={t("releaseRun.commandHint")}
            value={step.command}
            code
            onChange={(value) => {
              onChange({ ...step, command: value });
            }}
            testId={`${testId}-command`}
          />
          <span className="release-steps__row">
            <label className="release-steps__timeout">
              <span>{t("releaseRun.timeoutField")}</span>
              <input
                type="number"
                className="input"
                min={1}
                max={3600}
                value={step.timeout_secs}
                onChange={(event) => {
                  onChange({ ...step, timeout_secs: Number(event.target.value) || 0 });
                }}
                data-testid={`${testId}-timeout`}
              />
            </label>
            <label className="label-dialog__label">
              <input
                type="checkbox"
                checked={step.irreversible}
                onChange={(event) => {
                  onChange({ ...step, irreversible: event.target.checked });
                }}
                data-testid={`${testId}-irreversible`}
              />
              <span>{t("releaseRun.irreversibleField")}</span>
            </label>
          </span>
        </>
      )}
      <ProblemLines texts={problems} testId={`${testId}-problem`} />
    </li>
  );
}

/**
 * The step list: one card per step, then the kind to add, "Schritt hinzufügen" and, while the list
 * is the repository's own, "Standardschritte".
 */
export function StepsEditor({
  ids,
  rows,
  onDefaults,
  problems,
  onEdit,
  onReset,
}: {
  readonly ids: string;
  readonly rows: readonly StepRow[];
  /** The list shown is the defaults. */
  readonly onDefaults: boolean;
  readonly problems: readonly StepProblem[];
  readonly onEdit: (rows: readonly StepRow[]) => void;
  readonly onReset: () => void;
}) {
  const [adding, setAdding] = useState<ReleaseStepKind>("command");
  const list = useRef<HTMLOListElement>(null);
  const steps = rows.map((r) => r.step);
  const addable = addableKinds(steps);
  const kind = addable.includes(adding) ? adding : (addable[0] ?? "command");
  /** Brings the step just added into the scrolling list and focuses its first field. */
  const revealLast = () => {
    requestAnimationFrame(() => {
      const el = list.current?.lastElementChild;
      if (el == null) return;
      el.scrollIntoView({ block: "nearest" });
      el.querySelector<HTMLElement>("input, select, textarea")?.focus();
    });
  };
  return (
    <fieldset className="release-steps">
      <legend className="label-dialog__field release-steps__legend">
        {t("releaseRun.stepsLegend")}
        {onDefaults && (
          <span className="release-run__badge release-run__badge--quiet">
            {t("releaseRun.stepsDefault")}
          </span>
        )}
      </legend>
      <ol className="release-steps__list" ref={list}>
        {rows.map((row, i) => (
          <StepEditor
            key={row.id}
            ids={`${ids}-step-${String(row.id)}`}
            index={i}
            step={row.step}
            first={i === 0}
            last={i === rows.length - 1}
            problems={problemsOf(problems, i)}
            onChange={(next) => {
              onEdit(rows.map((r) => (r.id === row.id ? { id: r.id, step: next } : r)));
            }}
            onMove={(by) => {
              const next = rows.filter((r) => r.id !== row.id);
              next.splice(i + by, 0, row);
              onEdit(next);
            }}
            onRemove={() => {
              onEdit(rows.filter((r) => r.id !== row.id));
            }}
          />
        ))}
      </ol>
      <ProblemLines texts={problemsOf(problems, null)} />
      <div className="release-steps__add">
        <select
          className="input"
          aria-label={t("releaseRun.addStep")}
          value={kind}
          onChange={(event) => {
            setAdding(event.target.value as ReleaseStepKind);
          }}
          data-testid="release-settings-kind"
        >
          {addable.map((k) => (
            <option key={k} value={k}>
              {t(KIND_TEXT[k])}
            </option>
          ))}
        </select>
        <Button
          variant="secondary"
          onClick={() => {
            onEdit([...rows, rowOf(newStep(kind))]);
            revealLast();
          }}
          data-testid="release-settings-add"
        >
          <Icon name="plus" />
          {t("releaseRun.addStep")}
        </Button>
        {!onDefaults && (
          <Button variant="secondary" onClick={onReset} data-testid="release-settings-reset">
            {t("releaseRun.stepsReset")}
          </Button>
        )}
      </div>
    </fieldset>
  );
}
