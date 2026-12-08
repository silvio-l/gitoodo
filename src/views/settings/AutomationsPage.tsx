// Prompt automations (#351): list with state, last and next run and outcome, switches, run now,
// editing and presets. The core validates and writes the job file; the dispatcher runs the jobs.

import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type SyntheticEvent,
} from "react";
import {
  automations,
  type AutomationError,
  type AutomationsReply,
  type AutomationsRequest,
  type EventKind,
  type JobView,
  type Precheck,
} from "../../core/automationsApi";
import { formatAge, formatDateTime, formatSoon, t, type MessageKey } from "../../i18n";
import { useDraft } from "../../state/drafts";
import { useNow } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { AdvancedSection } from "./AdvancedSection";
import { Icon } from "../../ui/Icon";
import { Page, Switch, type PageProps } from "./GeneralPages";
import { Chip, type ChipTone } from "../../ui/Chip";
import {
  OUTCOME_LABELS,
  PRESETS,
  STATE_LABELS,
  automationErrorText,
  canRunNow,
  canSwitch,
  checkForm,
  excerptOf,
  formChanged,
  formFromJob,
  isOverdue,
  jobFromForm,
  presetJob,
  rowState,
  scheduleText,
  textOf,
  type AutomationForm,
  type FormErrors,
  type FormField,
  type Preset,
  type RowState,
  type ScheduleKind,
} from "./automations";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { Input } from "../../ui/Input";
import { FolderButton } from "./FolderButton";
import { SectionHeader } from "../../ui/SectionHeader";
import { OrchestratorOnlyNote } from "./OrchestratorOnlyNote";
import { entryWaitsForOrchestrator } from "./structure";

const PAGE = "settings-automations";
/** How often the list refreshes while a run-now request waits for the dispatcher. */
const POLL_MS = 5_000;

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | {
      readonly state: "ready";
      readonly configError: AutomationError | null;
      readonly jobs: readonly JobView[];
    };

/**
 * An open form: `original` is the id being edited, `null` for a new job; `opened` is the form as
 * it opened, so a draft without changes does not hold the quit (#1386).
 */
interface Editor {
  readonly original: string | null;
  readonly form: AutomationForm;
  readonly opened: AutomationForm;
  readonly base: { readonly enabled: boolean; readonly precheck: Precheck };
  readonly errors: FormErrors;
}

const PRESET_TEXT: Readonly<
  Record<Preset, { readonly name: MessageKey; readonly hint: MessageKey }>
> = {
  daily: {
    name: "automations.presetDaily",
    hint: "automations.presetDailyHint",
  },
};

const KIND_LABELS: Readonly<Record<ScheduleKind, MessageKey>> = {
  interval: "automations.kindInterval",
  daily: "automations.kindDaily",
  cron: "automations.kindCron",
};

const EVENT_LABELS: Readonly<Record<EventKind, MessageKey>> = {
  issue_opened: "automations.eventIssueOpened",
  comment_created: "automations.eventCommentCreated",
  status_changed: "automations.eventStatusChanged",
};

/** Test ids stay stable for ids with characters a selector would trip over. */
function slug(id: string): string {
  return id.replace(/[^A-Za-z0-9_-]/g, "_");
}

function jobTestId(id: string): string {
  return `${PAGE}-job-${slug(id)}`;
}

/** The open form is kept as a draft (#1386): leaving the page and coming back finds it open. */
const DRAFT = "settings-automations-editor";

/** What the quit question names for an editor with changes, `null` without changes. */
function unsavedEditor(editor: Editor): string | null {
  if (!formChanged(editor.form, editor.opened)) return null;
  return editor.original === null
    ? t("quit.draftAutomationNew")
    : t("quit.draftAutomation", { id: editor.original });
}

function scheduleLine(view: JobView): string {
  const { key, params } = scheduleText(view.job.schedule);
  return t(key, params);
}

export function AutomationsPage({ onBack, settings }: PageProps) {
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [editor, setEditor] = useDraft<Editor>(DRAFT, unsavedEditor);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<AutomationError | null>(null);
  const [failed, setFailed] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const now = useNow(POLL_MS);
  // Buttons that leave with the editor or the delete confirmation would drop focus to the page,
  // and a refusal sits far above "Hinzufügen", so focus is placed after each step (#337): the
  // first refused field, a control named by its test ID, else the status line.
  const opener = useRef<string | null>(null);
  const statusLine = useRef<HTMLParagraphElement>(null);
  const [settled, setSettled] = useState<{
    readonly field?: true;
    readonly testId?: string | null;
  } | null>(null);
  useEffect(() => {
    if (settled === null) return;
    const target =
      settled.field === true
        ? document.querySelector<HTMLElement>(`[data-testid="${PAGE}-form"] [aria-invalid="true"]`)
        : settled.testId != null
          ? document.querySelector<HTMLElement>(`[data-testid="${settled.testId}"]`)
          : null;
    (target ?? statusLine.current)?.focus();
  }, [settled]);
  // The opener is found again by its test ID: an edit button is replaced while its form is open.
  const rememberOpener = () => {
    const active = document.activeElement;
    opener.current = active instanceof HTMLElement ? active.getAttribute("data-testid") : null;
  };

  // `announce`: a reload the user asked for says so and keeps the focus on the page, because the
  // error bar with its button goes away once the file reads again.
  const reload = useCallback((announce = false) => {
    automations({ action: "list" }).then(
      (reply) => {
        if (reply.outcome === "ok") {
          setLoad({ state: "ready", configError: reply.config_error, jobs: reply.jobs });
          if (announce && reply.config_error === null) {
            setStatus(t("automations.reloaded"));
            setSettled({});
          }
        } else setLoad({ state: "failed" });
      },
      () => {
        setLoad({ state: "failed" });
      },
    );
  }, []);

  useEffect(() => {
    reload();
  }, [reload]);

  const waiting =
    load.state === "ready" && load.jobs.some((view) => view.run_requested || isOverdue(view, now));
  useEffect(() => {
    if (!waiting) return undefined;
    const id = window.setInterval(() => {
      reload();
    }, POLL_MS);
    return () => {
      window.clearInterval(id);
    };
  }, [waiting, reload]);

  /** Sends one change; `done` names what happened once the core accepted it. */
  const send = (request: AutomationsRequest, done: string, after?: () => void) => {
    if (busy) return;
    setBusy(true);
    setRefused(null);
    setFailed(false);
    setStatus(null);
    automations(request).then(
      (reply: AutomationsReply) => {
        setBusy(false);
        if (reply.outcome === "invalid") {
          setRefused(reply.error);
          setSettled({ testId: `${PAGE}-form-save` });
          return;
        }
        setLoad({ state: "ready", configError: reply.config_error, jobs: reply.jobs });
        setStatus(done);
        after?.();
      },
      () => {
        setBusy(false);
        setFailed(true);
      },
    );
  };

  const jobs = load.state === "ready" ? load.jobs : [];
  const locked = load.state === "ready" && load.configError !== null;
  const ids = jobs.map((view) => view.job.id);
  // A kept draft of a job that is gone (deleted in the file meanwhile) has no form to show.
  const editedId = editor?.original ?? null;
  const orphaned =
    load.state === "ready" &&
    load.configError === null &&
    editedId !== null &&
    !ids.includes(editedId);
  useEffect(() => {
    if (orphaned) setEditor(null);
  }, [orphaned, setEditor]);

  const openPreset = (preset: Preset) => {
    const job = presetJob(preset, ids);
    setConfirming(null);
    setRefused(null);
    rememberOpener();
    const form = formFromJob(job);
    setEditor({
      original: null,
      form,
      opened: form,
      base: { enabled: job.enabled, precheck: job.precheck },
      errors: {},
    });
  };

  const save = (current: Editor) => {
    const taken = ids.filter((id) => id !== current.original);
    const errors = checkForm(current.form, taken);
    if (Object.keys(errors).length > 0) {
      setEditor({ ...current, errors });
      setSettled({ field: true });
      return;
    }
    const job = jobFromForm(current.form, current.base);
    const done =
      current.original === null
        ? t("automations.added", { id: job.id })
        : t("automations.saved", { id: job.id });
    send({ action: "save", original: current.original, job }, done, () => {
      setEditor(null);
      setSettled({});
    });
  };

  const editorView = (current: Editor) => (
    <AutomationEditor
      editor={current}
      busy={busy}
      refused={refused}
      onChange={(next) => {
        setEditor(next);
        setRefused(null);
      }}
      onCancel={() => {
        setEditor(null);
        setRefused(null);
        setSettled({ testId: opener.current });
      }}
      onSave={save}
    />
  );

  return (
    <Page
      page="automations"
      title={t("automations.title")}
      hint={t("automations.hint")}
      onBack={onBack}
    >
      {entryWaitsForOrchestrator("automations", settings.app_mode) && (
        <OrchestratorOnlyNote testId={`${PAGE}-orchestrator-only`} />
      )}
      {load.state === "loading" && (
        <EmptyState role="status" data-testid={`${PAGE}-loading`}>
          {t("automations.loading")}
        </EmptyState>
      )}
      {load.state === "failed" && (
        <ErrorBar
          message={t("automations.loadFailed")}
          actionLabel={t("automations.retryLoad")}
          onAction={() => {
            setLoad({ state: "loading" });
            reload(true);
          }}
          log
          testId={`${PAGE}-load-error`}
        />
      )}
      {load.state === "ready" && load.configError !== null && (
        <ErrorBar
          message={t("automations.configError", {
            message: textOf(automationErrorText(load.configError)),
          })}
          actionLabel={t("automations.retryLoad")}
          onAction={() => {
            reload(true);
          }}
          testId={`${PAGE}-config-error`}
        />
      )}
      {/* A broken file lists nothing; "no automations yet" would be wrong there (it may hold jobs). */}
      {load.state === "ready" && !(locked && jobs.length === 0) && (
        <section
          className="settings-section"
          aria-labelledby={`${PAGE}-list-title`}
          data-testid={`${PAGE}-list`}
        >
          <SectionHeader title={t("automations.listTitle")} id={`${PAGE}-list-title`} />
          {jobs.length === 0 ? (
            <EmptyState className="automation-empty" data-testid={`${PAGE}-empty`}>
              {t("automations.empty")}
            </EmptyState>
          ) : (
            <Card as="ul">
              {jobs.map((view) => (
                <JobRow
                  key={view.job.id}
                  view={view}
                  now={now}
                  busy={busy || locked}
                  confirming={confirming === view.job.id}
                  editing={editor?.original === view.job.id}
                  onToggle={(enabled) => {
                    const id = view.job.id;
                    send(
                      { action: "set_enabled", id, enabled },
                      t(enabled ? "automations.enabledOn" : "automations.enabledOff", { id }),
                    );
                  }}
                  onRunNow={() => {
                    const id = view.job.id;
                    send({ action: "run_now", id }, t("automations.runRequested", { id }));
                  }}
                  onEdit={() => {
                    setConfirming(null);
                    setRefused(null);
                    rememberOpener();
                    const form = formFromJob(view.job);
                    setEditor({
                      original: view.job.id,
                      form,
                      opened: form,
                      base: { enabled: view.job.enabled, precheck: view.job.precheck },
                      errors: {},
                    });
                  }}
                  onAskDelete={() => {
                    setConfirming(view.job.id);
                    setSettled({ testId: `${jobTestId(view.job.id)}-confirm-cancel` });
                  }}
                  onCancelDelete={() => {
                    setConfirming(null);
                    setSettled({ testId: `${jobTestId(view.job.id)}-delete` });
                  }}
                  onDelete={() => {
                    const id = view.job.id;
                    send({ action: "delete", id }, t("automations.deleted", { id }), () => {
                      setConfirming(null);
                      if (editor?.original === id) setEditor(null);
                      setSettled({});
                    });
                  }}
                >
                  {editor !== null && editor.original === view.job.id && editorView(editor)}
                </JobRow>
              ))}
            </Card>
          )}
        </section>
      )}
      {load.state === "ready" && editor !== null && editor.original === null && (
        <section
          className="settings-section"
          aria-labelledby={`${PAGE}-new-title`}
          data-testid={`${PAGE}-new`}
        >
          <SectionHeader title={t("automations.formNew")} id={`${PAGE}-new-title`} />
          <Card className="automation-new">{editorView(editor)}</Card>
        </section>
      )}
      {load.state === "ready" && (
        <AdvancedSection
          testId={`${PAGE}-presets-section`}
          label={t("automations.presetsTitle")}
          defaultOpen={jobs.length === 0}
        >
          <Presets disabled={busy || locked} onUse={openPreset} />
        </AdvancedSection>
      )}
      {failed && <ErrorBar message={t("automations.actionFailed")} log testId={`${PAGE}-error`} />}
      {refused !== null && editor === null && (
        <ErrorBar
          message={t("automations.refused", { message: textOf(automationErrorText(refused)) })}
          testId={`${PAGE}-refused`}
        />
      )}
      {load.state === "ready" && (
        <p
          ref={statusLine}
          className="settings-status"
          aria-live="polite"
          tabIndex={-1}
          data-testid={`${PAGE}-status`}
        >
          {status}
        </p>
      )}
    </Page>
  );
}

const STATE_TONES: Record<RowState, ChipTone> = {
  replaced: "outline",
  ok: "selected",
  failed: "error",
  retrying: "outline",
  requested: "outline",
  off: "neutral",
  new: "neutral",
};

function StateChip({ view, testId }: { readonly view: JobView; readonly testId: string }) {
  const state = rowState(view);
  return (
    <Chip
      tone={STATE_TONES[state]}
      className="automation-chip"
      data-testid={`${testId}-state`}
      data-state={state}
    >
      {state === "ok" && <Icon name="check" />}
      {t(STATE_LABELS[state])}
    </Chip>
  );
}

function PrecheckLine({
  precheck,
  testId,
}: {
  readonly precheck: Precheck;
  readonly testId: string;
}) {
  let label: string;
  let detail: ReactNode = null;
  switch (precheck.kind) {
    case "wake_digest":
      label = t("automations.precheckWake");
      break;
    case "memory_optimization":
      label = t("automations.precheckMemory");
      break;
    case "context_optimization":
      label = t("automations.precheckContext");
      break;
    case "log_audit":
      label = t("automations.precheckLogs");
      break;
    case "shell":
      label = t("automations.precheckShell");
      detail = (
        <code className="automation-code" data-testid={`${testId}-command`}>
          {precheck.command}
        </code>
      );
      break;
    case "event":
      label = t("automations.precheckEvent", { repo: precheck.repo });
      detail = (
        <span data-testid={`${testId}-events`}>
          {precheck.events.map((event) => t(EVENT_LABELS[event])).join(", ")}
        </span>
      );
      break;
  }
  const readOnly = precheck.kind !== "wake_digest";
  return (
    <div className="automation-meta__item" data-testid={testId} data-kind={precheck.kind}>
      <dt>{t("automations.precheck")}</dt>
      <dd>
        <span className="automation-precheck">
          {readOnly && (
            <span
              className="automation-lock"
              title={t("automations.precheckLocked")}
              data-testid={`${testId}-locked`}
            >
              <Icon name="lock" />
              <span className="visually-hidden">{t("automations.precheckLocked")}</span>
            </span>
          )}
          {label}
        </span>
        {detail}
      </dd>
    </div>
  );
}

function RunTimes({
  view,
  now,
  testId,
}: {
  readonly view: JobView;
  readonly now: number;
  readonly testId: string;
}) {
  const last = view.last_run === null ? null : view.last_run * 1000;
  const next = view.next_run === null ? null : view.next_run * 1000;
  return (
    <>
      <div className="automation-meta__item" data-testid={`${testId}-last`}>
        <dt>{t("automations.lastRun")}</dt>
        <dd>
          {last === null ? (
            t("automations.never")
          ) : (
            <>
              <time dateTime={new Date(last).toISOString()} title={formatDateTime(last)}>
                {formatAge(Math.max(0, now - last))}
              </time>
              {view.last !== null && (
                <span
                  className={`automation-outcome automation-outcome--${view.last.outcome}`}
                  data-testid={`${testId}-outcome`}
                  data-outcome={view.last.outcome}
                >
                  {t(OUTCOME_LABELS[view.last.outcome])}
                </span>
              )}
            </>
          )}
        </dd>
      </div>
      <div className="automation-meta__item" data-testid={`${testId}-next`}>
        <dt>{t("automations.nextRun")}</dt>
        <dd>
          {next === null || !view.job.enabled ? (
            t("automations.notScheduled")
          ) : (
            <>
              <time dateTime={new Date(next).toISOString()} title={formatDateTime(next)}>
                {next <= now
                  ? t(view.retrying ? "automations.dueNow" : "automations.catchUp")
                  : formatSoon(next, now)}
              </time>
              {view.retrying && (
                <span className="automation-outcome" data-testid={`${testId}-retry`}>
                  {t("automations.retry", { attempts: view.attempts })}
                </span>
              )}
            </>
          )}
        </dd>
      </div>
    </>
  );
}

function JobRow({
  view,
  now,
  busy,
  confirming,
  editing,
  onToggle,
  onRunNow,
  onEdit,
  onAskDelete,
  onCancelDelete,
  onDelete,
  children,
}: {
  readonly view: JobView;
  readonly now: number;
  readonly busy: boolean;
  readonly confirming: boolean;
  readonly editing: boolean;
  readonly onToggle: (enabled: boolean) => void;
  readonly onRunNow: () => void;
  readonly onEdit: () => void;
  readonly onAskDelete: () => void;
  readonly onCancelDelete: () => void;
  readonly onDelete: () => void;
  readonly children: ReactNode;
}) {
  const id = view.job.id;
  const testId = jobTestId(id);
  const excerpt = excerptOf(view);
  const runnable = canRunNow(view);
  return (
    <li className="automation-row" data-testid={testId}>
      <div className="automation-row__head">
        <Switch
          testId={`${testId}-enabled`}
          label={id}
          hint={scheduleLine(view)}
          checked={view.job.enabled}
          disabled={busy || !canSwitch(view)}
          onChange={onToggle}
        />
        <StateChip view={view} testId={testId} />
      </div>
      {/* A replaced job never runs again: its notice says what to do, run times would not. */}
      {!view.replaced && (
        <dl className="automation-meta">
          <PrecheckLine precheck={view.job.precheck} testId={`${testId}-precheck`} />
          <RunTimes view={view} now={now} testId={testId} />
        </dl>
      )}
      {view.replaced && (
        <p className="automation-replaced" data-testid={`${testId}-replaced`}>
          {t("automations.replacedNotice")}
        </p>
      )}
      {view.failure !== null && !view.replaced && (
        <p className="automation-failure" data-testid={`${testId}-failure`}>
          {t("automations.failureNotice", {
            when: formatAge(Math.max(0, now - view.failure.at * 1000)),
          })}
        </p>
      )}
      {excerpt !== null && !view.replaced && (
        <details className="automation-excerpt" data-testid={`${testId}-excerpt`}>
          <summary data-testid={`${testId}-excerpt-toggle`}>{t("automations.excerpt")}</summary>
          <pre tabIndex={0} data-testid={`${testId}-excerpt-text`}>
            {excerpt}
          </pre>
        </details>
      )}
      {!editing && !confirming && (
        <div className="automation-actions">
          {!view.replaced && (
            <Button
              variant="secondary"
              busy={busy}
              disabled={!runnable}
              aria-label={t("automations.runNowLabel", { id })}
              aria-describedby={view.job.enabled ? undefined : `${testId}-run-now-hint`}
              onClick={onRunNow}
              data-testid={`${testId}-run-now`}
            >
              {t("automations.runNow")}
            </Button>
          )}
          <Button
            variant="secondary"
            busy={busy}
            aria-label={t("automations.editLabel", { id })}
            onClick={onEdit}
            data-testid={`${testId}-edit`}
          >
            {t("automations.edit")}
          </Button>
          <button
            type="button"
            className="icon-button automation-actions__delete"
            disabled={busy}
            aria-label={t("automations.deleteLabel", { id })}
            title={t("automations.delete")}
            onClick={onAskDelete}
            data-testid={`${testId}-delete`}
          >
            <Icon name="remove" />
          </button>
          {!view.job.enabled && !view.replaced && (
            <span className="automation-actions__hint" id={`${testId}-run-now-hint`}>
              {t("automations.runNowOff")}
            </span>
          )}
        </div>
      )}
      {confirming && (
        <div
          className="account-confirm automation-confirm"
          role="group"
          aria-label={t("automations.confirmDelete", { id })}
          data-testid={`${testId}-confirm`}
          onKeyDown={(event) => {
            if (event.key === "Escape" && !busy) {
              event.stopPropagation();
              onCancelDelete();
            }
          }}
        >
          <span>{t("automations.confirmDelete", { id })}</span>
          <div className="account-confirm__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={onCancelDelete}
              data-testid={`${testId}-confirm-cancel`}
            >
              {t("automations.cancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              onClick={onDelete}
              data-testid={`${testId}-confirm-delete`}
            >
              {t("automations.deleteConfirm")}
            </Button>
          </div>
        </div>
      )}
      {children}
    </li>
  );
}

function Presets({
  disabled,
  onUse,
}: {
  readonly disabled: boolean;
  readonly onUse: (preset: Preset) => void;
}) {
  return (
    <section
      className="settings-section"
      aria-labelledby={`${PAGE}-presets-title`}
      data-testid={`${PAGE}-presets`}
    >
      <SectionHeader title={t("automations.presetsTitle")} id={`${PAGE}-presets-title`} hidden />
      <p className="automation-section-hint">{t("automations.presetsHint")}</p>
      <Card as="ul">
        {PRESETS.map((preset) => {
          const text = PRESET_TEXT[preset];
          const name = t(text.name);
          return (
            <li key={preset} className="automation-preset" data-testid={`${PAGE}-preset-${preset}`}>
              <span className="list-row__text">
                <span className="list-row__label">{name}</span>
                <span className="settings-switch__hint">{t(text.hint)}</span>
              </span>
              <Button
                variant="secondary"
                disabled={disabled}
                aria-label={t("automations.presetUseLabel", { name })}
                onClick={() => {
                  onUse(preset);
                }}
                data-testid={`${PAGE}-preset-${preset}-use`}
              >
                {t("automations.presetUse")}
              </Button>
            </li>
          );
        })}
      </Card>
    </section>
  );
}

/** Ids for `aria-describedby`: the hint and, while wrong, the error. */
function describedBy(testId: string, hint: boolean, error: MessageKey | undefined) {
  const ids = [hint ? `${testId}-hint` : null, error ? `${testId}-error` : null].filter(
    (id) => id !== null,
  );
  return ids.length === 0 ? undefined : ids.join(" ");
}

function FieldError({
  testId,
  error,
}: {
  readonly testId: string;
  readonly error: MessageKey | undefined;
}) {
  if (error === undefined) return null;
  return (
    <span
      className="dispatcher-error"
      id={`${testId}-error`}
      role="alert"
      data-testid={`${testId}-error`}
    >
      {t(error)}
    </span>
  );
}

interface FieldProps {
  readonly testId: string;
  readonly label: string;
  readonly hint?: string;
  readonly value: string;
  readonly error: MessageKey | undefined;
  readonly disabled: boolean;
  readonly onChange: (value: string) => void;
}

function TextField({
  testId,
  label,
  hint,
  value,
  error,
  disabled,
  onChange,
  multiline = false,
  narrow = false,
  inputRef,
  folder = false,
}: FieldProps & {
  readonly multiline?: boolean;
  readonly narrow?: boolean;
  readonly inputRef?: React.Ref<HTMLInputElement>;
  /** Adds the choose-folder button (#728). */
  readonly folder?: boolean;
}) {
  const common = {
    id: `${testId}-input`,
    value,
    disabled,
    "aria-invalid": error !== undefined,
    "aria-describedby": describedBy(testId, hint !== undefined, error),
    "data-testid": `${testId}-input`,
  };
  return (
    <div
      className={`settings-labels wizard-field${narrow ? " automation-field--narrow" : ""}`}
      data-testid={testId}
    >
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      {multiline ? (
        <textarea
          {...common}
          className="input automation-textarea"
          rows={4}
          onChange={(e) => {
            onChange(e.target.value);
          }}
        />
      ) : folder ? (
        <div className="folder-field">
          <Input
            {...common}
            ref={inputRef}
            type="text"
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => {
              onChange(e.target.value);
            }}
          />
          <FolderButton
            testId={`${testId}-choose`}
            start={value}
            disabled={disabled}
            onPick={onChange}
          />
        </div>
      ) : (
        <Input
          {...common}
          ref={inputRef}
          type="text"
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => {
            onChange(e.target.value);
          }}
        />
      )}
      {hint !== undefined && (
        <span className="wizard-hint" id={`${testId}-hint`}>
          {hint}
        </span>
      )}
      <FieldError testId={testId} error={error} />
    </div>
  );
}

function AutomationEditor({
  editor,
  busy,
  refused,
  onChange,
  onCancel,
  onSave,
}: {
  readonly editor: Editor;
  readonly busy: boolean;
  readonly refused: AutomationError | null;
  readonly onChange: (next: Editor) => void;
  readonly onCancel: () => void;
  readonly onSave: (editor: Editor) => void;
}) {
  const { form, errors } = editor;
  const formId = `${PAGE}-form`;
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => {
    first.current?.focus();
  }, []);

  const set = (field: FormField | "kind" | "windowed", patch: Partial<AutomationForm>) => {
    // A window error belongs to both ends, so editing either end (or the switch) clears both.
    const cleared = new Set<string>(
      field === "from" || field === "to" || field === "windowed" ? ["from", "to"] : [field],
    );
    const nextErrors: FormErrors = Object.fromEntries(
      Object.entries(errors).filter(([key]) => !cleared.has(key)),
    );
    onChange({ ...editor, form: { ...form, ...patch }, errors: nextErrors });
  };

  const onSubmit = (event: SyntheticEvent) => {
    event.preventDefault();
    if (!busy) onSave(editor);
  };

  const title =
    editor.original === null ? null : t("automations.formEdit", { id: editor.original });
  return (
    <form
      className="dispatcher-form automation-form"
      noValidate
      onSubmit={onSubmit}
      aria-label={title ?? t("automations.formNew")}
      data-testid={formId}
    >
      {title !== null && <h4 className="automation-form__title">{title}</h4>}
      <TextField
        testId={`${formId}-id`}
        label={t("automations.idLabel")}
        hint={t("automations.idHint")}
        value={form.id}
        error={errors.id}
        disabled={busy}
        inputRef={first}
        onChange={(id) => {
          set("id", { id });
        }}
      />
      <div className="settings-labels wizard-field" data-testid={`${formId}-kind`}>
        <span className="wizard-label" aria-hidden="true">
          {t("automations.scheduleLabel")}
        </span>
        <fieldset
          className="settings-segments"
          disabled={busy}
          data-testid={`${formId}-kind-options`}
        >
          <legend className="visually-hidden">{t("automations.scheduleLabel")}</legend>
          {(Object.keys(KIND_LABELS) as ScheduleKind[]).map((kind) => (
            <label key={kind} className="settings-segment" data-testid={`${formId}-kind-${kind}`}>
              <input
                className="visually-hidden"
                type="radio"
                name={`${formId}-kind`}
                checked={form.kind === kind}
                onChange={() => {
                  set("kind", { kind });
                }}
                data-testid={`${formId}-kind-${kind}-input`}
              />
              <span>{t(KIND_LABELS[kind])}</span>
            </label>
          ))}
        </fieldset>
      </div>
      {form.kind === "interval" && (
        <>
          <div className="automation-every" data-testid={`${formId}-every`}>
            <TextField
              testId={`${formId}-every-minutes`}
              label={t("automations.every")}
              hint={t("automations.everyHint")}
              value={form.every}
              error={errors.every}
              disabled={busy}
              narrow
              onChange={(every) => {
                set("every", { every });
              }}
            />
            <span className="automation-every__unit" aria-hidden="true">
              {t("automations.minutesUnit")}
            </span>
          </div>
          <Switch
            testId={`${formId}-window`}
            label={t("automations.window")}
            hint={t("automations.windowHint")}
            checked={form.windowed}
            disabled={busy}
            onChange={(windowed) => {
              set("windowed", { windowed });
            }}
          />
          {form.windowed && (
            <div className="automation-pair" data-testid={`${formId}-window-times`}>
              <TextField
                testId={`${formId}-from`}
                label={t("automations.from")}
                value={form.from}
                error={errors.from}
                disabled={busy}
                narrow
                onChange={(from) => {
                  set("from", { from });
                }}
              />
              <TextField
                testId={`${formId}-to`}
                label={t("automations.to")}
                value={form.to}
                error={errors.to}
                disabled={busy}
                narrow
                onChange={(to) => {
                  set("to", { to });
                }}
              />
              <span className="wizard-hint automation-pair__hint">{t("automations.timeHint")}</span>
            </div>
          )}
        </>
      )}
      {form.kind === "daily" && (
        <TextField
          testId={`${formId}-at`}
          label={t("automations.at")}
          hint={t("automations.timeHint")}
          value={form.at}
          error={errors.at}
          disabled={busy}
          narrow
          onChange={(at) => {
            set("at", { at });
          }}
        />
      )}
      {form.kind === "cron" && (
        <TextField
          testId={`${formId}-expr`}
          label={t("automations.expr")}
          hint={t("automations.exprHint")}
          value={form.expr}
          error={errors.expr}
          disabled={busy}
          onChange={(expr) => {
            set("expr", { expr });
          }}
        />
      )}
      <TextField
        testId={`${formId}-prompt`}
        label={t("automations.prompt")}
        hint={t("automations.promptHint")}
        value={form.prompt}
        error={errors.prompt}
        disabled={busy}
        multiline
        onChange={(prompt) => {
          set("prompt", { prompt });
        }}
      />
      <TextField
        testId={`${formId}-directory`}
        folder
        label={t("automations.directory")}
        hint={t("automations.directoryHint")}
        value={form.directory}
        error={errors.directory}
        disabled={busy}
        onChange={(directory) => {
          set("directory", { directory });
        }}
      />
      <dl className="automation-meta">
        <PrecheckLine precheck={editor.base.precheck} testId={`${formId}-precheck`} />
      </dl>
      {editor.original === null && (
        <p className="wizard-hint" data-testid={`${formId}-precheck-new`}>
          {t("automations.precheckNew")}
        </p>
      )}
      {refused !== null && (
        <ErrorBar
          message={t("automations.refused", { message: textOf(automationErrorText(refused)) })}
          testId={`${formId}-refused`}
        />
      )}
      <div className="wizard-actions">
        <Button variant="secondary" busy={busy} onClick={onCancel} data-testid={`${formId}-cancel`}>
          {t("automations.cancel")}
        </Button>
        <Button type="submit" variant="primary" busy={busy} data-testid={`${formId}-save`}>
          {editor.original === null ? t("automations.add") : t("automations.save")}
        </Button>
      </div>
    </form>
  );
}
