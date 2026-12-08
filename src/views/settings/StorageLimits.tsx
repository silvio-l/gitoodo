// Cleanup limits on Settings › Storage (#771, #1809): what stays free for you on the disk (the
// one space setting, with a status line from the dispatcher's measurement), when unsaved
// leftovers go and when orphaned work branches go on the forge. Stored in the `dispatch` block
// (`DispatcherForm`), each field saving by itself like on the other settings pages (#935): the
// form is read fresh and only that field changes; the core refuses a value at its field.

import { useEffect, useState, type ReactNode } from "react";
import {
  dispatcherSettings,
  saveDispatcherSettings,
  type DispatcherForm,
  type Problem,
} from "../../core/api";
import type { BuildBudget, DiskUsage } from "../../core/types";
import { t } from "../../i18n";
import { Card } from "../../ui/Card";
import { Input } from "../../ui/Input";
import { fieldDescribedBy } from "../../ui/field";
import { errorsByField, formWith, problemText } from "./dispatcher";
import { SaveStatus, useInstantSave, useTextCommit } from "./SaveStatus";
import { cleanupGb, keepFreeStatus, keepFreeStored, type LimitField } from "./cleanupLimits";

const PAGE = "settings-storage";

function fieldId(field: LimitField): string {
  return `${PAGE}-${field.replaceAll("_", "-")}`;
}

/** A number with the label and hint left and a narrow field with its unit, like the days. */
function LimitInput({
  field,
  label,
  hint,
  unit,
  stored,
  problem,
  placeholder,
  toStored = (text) => text.trim(),
  toShown = (value) => value,
  onSave,
}: {
  readonly field: LimitField;
  readonly label: string;
  readonly hint: ReactNode;
  readonly unit: string;
  readonly stored: string;
  readonly problem: Problem | undefined;
  /** Shown in the empty field ("Automatisch"). */
  readonly placeholder?: string;
  /** The typed text as the stored value. */
  readonly toStored?: (text: string) => string;
  readonly toShown?: (value: string) => string;
  readonly onSave: (field: LimitField, value: string) => void;
}) {
  const testId = fieldId(field);
  const input = useTextCommit({
    stored: toShown(stored),
    onCommit: (text) => {
      const value = toStored(text);
      if (value === stored && problem === undefined) return "unchanged";
      onSave(field, value);
      return "saved";
    },
  });
  const error = problem === undefined ? null : problemText(problem);
  return (
    <div className="leitstand-days" data-testid={testId}>
      <label className="leitstand-days__text" htmlFor={`${testId}-input`}>
        <span className="list-row__label">{label}</span>
        <span className="settings-switch__hint" id={`${testId}-hint`}>
          {hint}
        </span>
      </label>
      <span className="leitstand-days__field">
        <Input
          id={`${testId}-input`}
          className={
            placeholder === undefined
              ? "leitstand-days__input"
              : "leitstand-days__input leitstand-days__input--word"
          }
          type="text"
          inputMode="decimal"
          autoComplete="off"
          placeholder={placeholder}
          value={input.value}
          aria-invalid={error !== null}
          aria-describedby={fieldDescribedBy(
            `${testId}-hint`,
            error === null ? undefined : `${testId}-error`,
          )}
          onChange={(e) => {
            input.onChange(e.target.value);
          }}
          onBlur={input.onBlur}
          onKeyDown={input.onKeyDown}
          data-testid={`${testId}-input`}
        />
        <span className="leitstand-days__unit" aria-hidden="true">
          {unit}
        </span>
      </span>
      {error !== null && (
        <span
          className="dispatcher-error"
          id={`${testId}-error`}
          role="alert"
          data-testid={`${testId}-error`}
        >
          {t(error.key, error.params)}
        </span>
      )}
    </div>
  );
}

/**
 * The status line under "Für dich frei halten" (#1809): free space, Gitoodo's working copies and
 * whether new workers start, worded like the dispatcher's wait reasons.
 */
function KeepFreeStatus({
  disk,
  budget,
}: {
  readonly disk: DiskUsage | null;
  readonly budget: BuildBudget | null;
}) {
  const lines = keepFreeStatus(disk, budget);
  if (lines.length === 0) return null;
  const held = lines.some((l) => l.held === true);
  return (
    <p
      className="settings-switch__hint storage-keep-free"
      role="status"
      data-state={held ? "held" : "start"}
      data-testid={`${PAGE}-keep-free-status`}
    >
      {lines.map((l) => t(l.key, l.params)).join(" ")}
    </p>
  );
}

/**
 * The limits, grouped where they act: on the disk (with `trees`, the switch for finished working
 * copies) and on the forge. `disk` and `budget` are the dispatcher's last measurement for the
 * status line. Without the limits (a core older than #771, or the settings could not be read)
 * only `trees` shows.
 */
export function StorageLimits({
  trees,
  disk = null,
  budget = null,
}: {
  readonly trees: ReactNode;
  readonly disk?: DiskUsage | null;
  readonly budget?: BuildBudget | null;
}) {
  const [form, setForm] = useState<DispatcherForm | null>(null);
  const [problems, setProblems] = useState<Partial<Record<LimitField, Problem>>>({});
  const save = useInstantSave();
  useEffect(() => {
    let live = true;
    dispatcherSettings().then(
      (settings) => {
        if (live) setForm(settings.form);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  const onSave = (field: LimitField, value: string) => {
    save.run(field, async () => {
      const fresh = await dispatcherSettings();
      const reply = await saveDispatcherSettings(formWith(fresh.form, field, value));
      if (reply.outcome === "invalid") {
        const problem = errorsByField(reply.errors)[field];
        // Refused for another setting (edited in the file): this save failed as a whole.
        if (problem === undefined) throw new Error("refused");
        setProblems((now) => ({ ...now, [field]: problem }));
        return;
      }
      setProblems((now) => ({ ...now, [field]: undefined }));
      setForm(reply.settings.form);
    });
  };

  const keep = form?.keep_free_gb ?? null;
  if (form === null || keep === null) {
    return trees === null ? null : <Card as="ul">{trees}</Card>;
  }
  const field = (name: LimitField) => ({
    field: name,
    stored: form[name] ?? "",
    problem: problems[name],
    onSave,
  });
  const bounds = cleanupGb(keep);
  const auto = t("storage.limitKeepAuto");
  return (
    <div className="storage-limits" data-testid={`${PAGE}-limits`}>
      <h3 className="settings-help__group" data-testid={`${PAGE}-limits-disk`}>
        {t("storage.limitsDisk")}
      </h3>
      <Card as="ul">
        {trees}
        <li className="leitstand-repo">
          <LimitInput
            {...field("keep_free_gb")}
            label={t("storage.limitKeepFree")}
            hint={
              keep.trim() === ""
                ? t("storage.limitKeepFreeAutoHint")
                : bounds === null
                  ? t("storage.limitKeepFreeOff")
                  : t("storage.limitKeepFreeHint", { start: bounds.start, goal: bounds.goal })
            }
            unit={t("storage.unitGb")}
            placeholder={auto}
            toStored={(text) => keepFreeStored(text, auto)}
          />
          <KeepFreeStatus disk={disk} budget={budget} />
        </li>
        <li className="leitstand-repo">
          <LimitInput
            {...field("leftover_expiry_days")}
            label={t("storage.limitLeftovers")}
            hint={t("storage.limitLeftoversHint")}
            unit={t("storage.unitDays")}
          />
        </li>
      </Card>
      <h3 className="settings-help__group" data-testid={`${PAGE}-limits-forge`}>
        {t("storage.limitsForge")}
      </h3>
      <Card as="ul">
        <li className="leitstand-repo">
          <LimitInput
            {...field("remote_branch_grace_hours")}
            label={t("storage.limitBranches")}
            hint={t("storage.limitBranchesHint")}
            unit={t("storage.unitHours")}
          />
        </li>
      </Card>
      <SaveStatus
        state={save.state}
        onRetry={save.retry}
        testId={`${PAGE}-limits`}
        message={t("storage.limitsFailed")}
      />
    </div>
  );
}
