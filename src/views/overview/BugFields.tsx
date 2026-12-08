// The bug form's own fields (#1852), below "What happened?" in the new-task dialog: how often
// and how bad (which sets the priority), where the report comes from and a log excerpt. What was
// expected and the steps go into "What happened?"; version and platform the worker finds itself
// (#2045), so the form stays short.

import type { BugFrequency, BugSeverity } from "../../core/api";
import { t, type MessageKey } from "../../i18n";
import { FREQUENCIES, SEVERITIES, linkProblem, type BugDraft, type BugSource } from "./bugReport";

const ID = "repo-task-new";

export const FREQUENCY_TEXT: Readonly<Record<BugFrequency, MessageKey>> = {
  always: "bugReport.frequencyAlways",
  sometimes: "bugReport.frequencySometimes",
  once: "bugReport.frequencyOnce",
};

export const SEVERITY_TEXT: Readonly<Record<BugSeverity, MessageKey>> = {
  crash: "bugReport.severityCrash",
  broken: "bugReport.severityBroken",
  annoying: "bugReport.severityAnnoying",
  cosmetic: "bugReport.severityCosmetic",
};

const SOURCES: readonly (readonly [BugSource, MessageKey])[] = [
  ["self", "bugReport.sourceSelf"],
  ["external", "bugReport.sourceExternal"],
];

export function BugFields({
  ids,
  bug,
  disabled,
  onChange,
  onSeverity,
}: {
  readonly ids: string;
  readonly bug: BugDraft;
  readonly disabled: boolean;
  readonly onChange: (change: Partial<BugDraft>) => void;
  readonly onSeverity: (severity: BugSeverity | null) => void;
}) {
  const badLink = linkProblem(bug);

  return (
    <div className="bug-fields" data-testid={`${ID}-bug`}>
      <div className="task-dialog__pair">
        <div className="task-dialog__pair-field">
          <label className="label-dialog__field" htmlFor={`${ids}-frequency`}>
            {t("bugReport.frequency")}
          </label>
          <select
            id={`${ids}-frequency`}
            className="input"
            value={bug.frequency ?? ""}
            disabled={disabled}
            onChange={(event) => {
              onChange({ frequency: FREQUENCIES.find((f) => f === event.target.value) ?? null });
            }}
            data-testid={`${ID}-frequency`}
          >
            <option value="">{t("bugReport.frequencyNone")}</option>
            {FREQUENCIES.map((f) => (
              <option key={f} value={f}>
                {t(FREQUENCY_TEXT[f])}
              </option>
            ))}
          </select>
        </div>
        <div className="task-dialog__pair-field">
          <label className="label-dialog__field" htmlFor={`${ids}-severity`}>
            {t("bugReport.severity")}
          </label>
          <select
            id={`${ids}-severity`}
            className="input"
            value={bug.severity ?? ""}
            disabled={disabled}
            aria-describedby={`${ids}-severity-hint`}
            onChange={(event) => {
              onSeverity(SEVERITIES.find((s) => s === event.target.value) ?? null);
            }}
            data-testid={`${ID}-severity`}
          >
            <option value="">{t("bugReport.severityNone")}</option>
            {SEVERITIES.map((s) => (
              <option key={s} value={s}>
                {t(SEVERITY_TEXT[s])}
              </option>
            ))}
          </select>
        </div>
      </div>
      <p className="label-dialog__hint" id={`${ids}-severity-hint`}>
        {t("bugReport.severityHint")}
      </p>

      <fieldset className="bug-fields__group">
        <legend className="label-dialog__field">{t("bugReport.source")}</legend>
        <div className="bug-fields__segments">
          {SOURCES.map(([source, text]) => (
            <label key={source} className="bug-fields__segment">
              <input
                className="visually-hidden"
                type="radio"
                name={`${ids}-source`}
                checked={bug.source === source}
                data-testid={`${ID}-source-${source}`}
                disabled={disabled}
                onChange={() => {
                  onChange({ source });
                }}
              />
              {t(text)}
            </label>
          ))}
        </div>
        {bug.source === "external" && (
          <>
            <div className="task-dialog__pair">
              <div className="task-dialog__pair-field">
                <label className="label-dialog__field" htmlFor={`${ids}-url`}>
                  {t("bugReport.url")}
                </label>
                <input
                  id={`${ids}-url`}
                  className="input"
                  type="url"
                  inputMode="url"
                  dir="ltr"
                  value={bug.url}
                  maxLength={500}
                  placeholder="https://"
                  disabled={disabled}
                  aria-invalid={badLink}
                  aria-describedby={badLink ? `${ids}-url-problem` : `${ids}-external-hint`}
                  onChange={(event) => {
                    onChange({ url: event.target.value });
                  }}
                  data-testid={`${ID}-url`}
                />
              </div>
              <div className="task-dialog__pair-field">
                <label className="label-dialog__field" htmlFor={`${ids}-reporter`}>
                  {t("bugReport.reporter")}
                </label>
                <input
                  id={`${ids}-reporter`}
                  className="input"
                  value={bug.reporter}
                  maxLength={100}
                  placeholder={t("bugReport.reporterExample")}
                  disabled={disabled}
                  onChange={(event) => {
                    onChange({ reporter: event.target.value });
                  }}
                  data-testid={`${ID}-reporter`}
                />
              </div>
            </div>
            {badLink ? (
              <p
                className="label-dialog__hint bug-fields__problem"
                id={`${ids}-url-problem`}
                data-testid={`${ID}-url-problem`}
              >
                {t("bugReport.urlProblem")}
              </p>
            ) : (
              <p className="label-dialog__hint" id={`${ids}-external-hint`}>
                {t("bugReport.externalHint")}
              </p>
            )}
          </>
        )}
      </fieldset>

      <details className="bug-fields__logs" open={bug.logs !== "" ? true : undefined}>
        <summary data-testid={`${ID}-logs-toggle`}>{t("bugReport.logs")}</summary>
        <textarea
          id={`${ids}-logs`}
          className="input bug-fields__log"
          rows={5}
          dir="ltr"
          spellCheck={false}
          aria-label={t("bugReport.logs")}
          aria-describedby={`${ids}-logs-hint`}
          value={bug.logs}
          disabled={disabled}
          onChange={(event) => {
            onChange({ logs: event.target.value });
          }}
          data-testid={`${ID}-logs`}
        />
        <p className="label-dialog__hint" id={`${ids}-logs-hint`}>
          {t("bugReport.logsHint")}
        </p>
      </details>
    </div>
  );
}
