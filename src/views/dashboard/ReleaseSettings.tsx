// The release settings of a repository (rules 4 to 10 and 14, #1146, #1147): the version logic,
// the assignment rules, the steps that run when a release completes and the task of the release
// session, each on its own tab. A ready-made setup fills all of them at once; everything stays
// editable and every change saves by itself, like the other repository settings (#926). The
// core's English texts (setup, command step and task names) show in the app's language by their
// ids (`releaseText.ts`).

import { useEffect, useId, useRef, useState } from "react";
import {
  releaseSessionTask,
  releaseSteps,
  setReleaseSessionTask,
  setReleaseSteps,
  type ReleaseStep,
  type StepProblem,
} from "../../core/releaseRun";
import {
  releaseRules,
  releaseRulesValidate,
  releaseStepsValidate,
  releaseTemplates,
  setReleaseRules,
  setVersionConfig,
  versionConfig,
  versionConfigValidate,
  versionTagPrefixSuggestion,
  withoutTemplateNames,
  type AssignmentRule,
  type ReleaseTemplates,
  type RuleProblem,
  type SetupId,
  type VersionConfig,
  type VersionProblem,
} from "../../core/releaseSetup";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Tabs } from "../../ui/Tabs";
import { TEXT_SAVE_DELAY_MS } from "../settings/autoSave";
import { SaveStatus, useInstantSave } from "../settings/SaveStatus";
import { Sheet, type ReleaseTarget } from "./ReleaseDialogs";
import { problemText, VersionEditor } from "./ReleaseVersionEditor";
import { RulesEditor } from "./ReleaseRulesEditor";
import { rowOf, StepsEditor, type StepRow } from "./ReleaseStepsEditor";
import {
  coreTask,
  knownTasks,
  localStep,
  SETUP_HINT,
  SETUP_TEXT,
  shownTask,
  type KnownTask,
} from "./releaseText";
import "./ReleaseView.css";

type Tab = "version" | "rules" | "steps" | "session";
const TABS: readonly Tab[] = ["version", "rules", "steps", "session"];

/** A part of the settings that saves on its own; one per tab. */
type Part = Tab;
const PARTS: readonly Part[] = TABS;

const TAB_TEXT: Readonly<Record<Tab, MessageKey>> = {
  version: "releaseSetup.tabVersion",
  rules: "releaseSetup.tabRules",
  steps: "releaseSetup.tabSteps",
  session: "releaseSetup.tabSession",
};

/** What the repository has stored, the base every change is measured against. */
interface Stored {
  readonly version: VersionConfig;
  readonly rules: readonly AssignmentRule[];
  readonly rulesDefault: boolean;
  readonly steps: readonly ReleaseStep[];
  readonly stepsDefault: boolean;
  /** The stored task, the core's text. */
  readonly task: string;
  readonly defaultTask: string;
  readonly templates: ReleaseTemplates;
  readonly known: readonly KnownTask[];
}

type Read =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | ({ readonly state: "ready" } & Stored);

/** A list part of the settings: edited from the stored one, or set back to the defaults. */
interface ListEdit {
  readonly edited: boolean;
  readonly reset: boolean;
}

const UNTOUCHED: ListEdit = { edited: false, reset: false };
const EDITED: ListEdit = { edited: true, reset: false };

interface Problems {
  readonly version: readonly VersionProblem[];
  readonly rules: readonly RuleProblem[];
  readonly steps: readonly StepProblem[];
}

const NO_PROBLEMS: Problems = { version: [], rules: [], steps: [] };

/** The first tab with a problem, `null` when there is none. */
function firstWithProblems(problems: Problems): Tab | null {
  if (problems.version.length > 0) return "version";
  if (problems.rules.length > 0) return "rules";
  if (problems.steps.length > 0) return "steps";
  return null;
}

/** The steps of a repository without its own: those of the plain setup. */
function defaultSteps(templates: ReleaseTemplates): readonly ReleaseStep[] {
  return (templates.setups.find((s) => s.id === "tag_and_release")?.steps ?? []).map(localStep);
}

/**
 * The release settings of a repository. Each changed part saves by itself once the core finds it
 * valid; a part with problems stays unsaved and opens its tab.
 */
export function ReleaseSettingsDialog({
  target,
  onSaved,
  onClose,
}: {
  readonly target: ReleaseTarget;
  readonly onSaved: () => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [read, setRead] = useState<Read>({ state: "loading" });
  const [tab, setTab] = useState<Tab>("version");
  const [version, setVersion] = useState<VersionConfig | null>(null);
  const [rules, setRules] = useState<readonly AssignmentRule[]>([]);
  const [rulesEdit, setRulesEdit] = useState<ListEdit>(UNTOUCHED);
  const [rows, setRows] = useState<readonly StepRow[]>([]);
  const [stepsEdit, setStepsEdit] = useState<ListEdit>(UNTOUCHED);
  const [task, setTask] = useState("");
  const [setup, setSetup] = useState<SetupId>("tag_and_release");
  const [applied, setApplied] = useState<SetupId | null>(null);
  const [problems, setProblems] = useState<Problems>(NO_PROBLEMS);
  const [warnings, setWarnings] = useState<readonly RuleProblem[]>([]);
  const [prefixFound, setPrefixFound] = useState<{
    readonly repo: string;
    readonly prefix: string | null;
  } | null>(null);

  // Read once per repository: the view re-renders with every poll and hands a new `target` object,
  // which must not throw away what the person is editing.
  const { accountId, fullName } = target;
  useEffect(() => {
    let live = true;
    Promise.all([
      versionConfig(accountId, fullName),
      releaseRules(accountId, fullName),
      releaseSteps(accountId, fullName),
      releaseSessionTask(accountId, fullName),
      releaseTemplates(),
    ]).then(
      ([v, r, s, session, templates]) => {
        if (!live) return;
        const known = knownTasks(session.default_task, templates);
        setRead({
          state: "ready",
          version: v,
          rules: r.rules,
          rulesDefault: r.defaults,
          steps: s.steps,
          stepsDefault: s.defaults,
          task: session.task,
          defaultTask: session.default_task,
          templates,
          known,
        });
        setVersion(v);
        setRules(r.rules);
        setRows(s.steps.map(rowOf));
        setTask(shownTask(session.task, known));
      },
      () => {
        if (live) setRead({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [accountId, fullName]);

  // The tag prefix the repository's tags have, read on the side: the settings never wait for it.
  const repoKey = `${accountId}/${fullName}`;
  useEffect(() => {
    let live = true;
    void versionTagPrefixSuggestion(accountId, fullName).then((prefix) => {
      if (live) setPrefixFound({ repo: `${accountId}/${fullName}`, prefix });
    });
    return () => {
      live = false;
    };
  }, [accountId, fullName]);
  const prefixSuggestion = prefixFound?.repo === repoKey ? prefixFound.prefix : null;

  const changed = () => {
    setWarnings([]);
  };
  const editVersion = (next: VersionConfig) => {
    setVersion(next);
    setProblems((p) => ({ ...p, version: [] }));
    changed();
    schedule("version");
  };
  const editRules = (next: readonly AssignmentRule[]) => {
    setRules(next);
    setRulesEdit(EDITED);
    setProblems((p) => ({ ...p, rules: [] }));
    changed();
    schedule("rules");
  };
  const editRows = (next: readonly StepRow[]) => {
    setRows(next);
    setStepsEdit(EDITED);
    setProblems((p) => ({ ...p, steps: [] }));
    changed();
    schedule("steps");
  };

  /** Copies a setup into every part and saves them at once; everything stays editable. */
  const apply = (id: SetupId) => {
    if (read.state !== "ready") return;
    const template = read.templates.setups.find((s) => s.id === id);
    if (template === undefined) return;
    setVersion(template.version);
    setRules(template.rules);
    setRulesEdit(EDITED);
    setRows(template.steps.map(localStep).map(rowOf));
    setStepsEdit(EDITED);
    setTask(shownTask(template.session_task ?? read.defaultTask, read.known));
    setProblems(NO_PROBLEMS);
    setApplied(id);
    changed();
    for (const part of PARTS) schedule(part, true);
  };

  // Every change saves by itself (#926, #935, #1139): each part waits a moment after its last
  // edit, is checked by the core and stored when it is valid; a part with problems stays unsaved
  // and opens its tab. One queue per dialog, so a part never writes an older value after a newer.
  const saving = useInstantSave();
  const latest = useRef({ read, version, rules, rulesEdit, rows, stepsEdit, task });
  useEffect(() => {
    latest.current = { read, version, rules, rulesEdit, rows, stepsEdit, task };
  });
  const timers = useRef(new Map<Part, number>());
  const pending = useRef(0);
  const [storedAny, setStoredAny] = useState(false);
  const [closing, setClosing] = useState(false);

  const savePart = async (part: Part): Promise<void> => {
    const now = latest.current;
    if (now.read.state !== "ready" || now.version === null) return;
    const base = now.read;
    if (part === "version") {
      const found = await versionConfigValidate(now.version);
      if (found.length > 0) {
        setProblems((p) => ({ ...p, version: found }));
        setTab("version");
        return;
      }
      const answer = await setVersionConfig(accountId, fullName, now.version);
      if (answer.outcome === "invalid") {
        setProblems((p) => ({ ...p, version: answer.problems }));
        setTab("version");
        return;
      }
    } else if (part === "rules") {
      const stored = withoutTemplateNames(now.rules, base.templates.rules);
      const reset = now.rulesEdit.reset;
      if (!reset) {
        const found = await releaseRulesValidate(stored);
        if (found.length > 0) {
          setProblems((p) => ({ ...p, rules: found }));
          setTab("rules");
          return;
        }
      }
      const answer = await setReleaseRules(accountId, fullName, reset ? null : stored);
      if (answer.outcome === "invalid") {
        setProblems((p) => ({ ...p, rules: answer.problems }));
        setTab("rules");
        return;
      }
      // Stored, but a rule names a release that is not open: say so on its tab.
      setWarnings(answer.warnings);
      if (answer.warnings.length > 0) setTab("rules");
    } else if (part === "steps") {
      const steps = now.rows.map((r) => r.step);
      const reset = now.stepsEdit.reset;
      if (!reset) {
        const found = await releaseStepsValidate(steps);
        if (found.length > 0) {
          setProblems((p) => ({ ...p, steps: found }));
          setTab("steps");
          return;
        }
      }
      const answer = await setReleaseSteps(accountId, fullName, reset ? null : steps);
      if (answer.outcome === "invalid") {
        setProblems((p) => ({ ...p, steps: answer.problems }));
        setTab("steps");
        return;
      }
    } else {
      const ownTask = coreTask(now.task, base.known).trim();
      const own = ownTask === "" || ownTask === base.defaultTask.trim() ? null : ownTask;
      await setReleaseSessionTask(accountId, fullName, own);
    }
    setStoredAny(true);
  };

  /** Saves `part` after a moment, or at once with `now` (a template, a reset, closing). */
  const schedule = (part: Part, now = false) => {
    const waiting = timers.current.get(part);
    if (waiting !== undefined) window.clearTimeout(waiting);
    else pending.current += 1;
    const fire = () => {
      timers.current.delete(part);
      saving.run(part, async () => {
        try {
          await savePart(part);
        } finally {
          pending.current = Math.max(0, pending.current - 1);
        }
      });
    };
    // Even "at once" waits for the next turn, so the save reads the state this change set.
    timers.current.set(part, window.setTimeout(fire, now ? 0 : TEXT_SAVE_DELAY_MS));
  };

  // Closing saves what still waits first, then closes once the queue is through.
  const close = () => {
    for (const part of [...timers.current.keys()]) schedule(part, true);
    setClosing(true);
  };
  useEffect(() => {
    if (!closing || saving.state === "saving" || pending.current > 0) return;
    // A failed save keeps the dialog open with "Try again"; it closes once that went through.
    if (saving.state === "failed") return;
    if (storedAny) onSaved();
    else onClose();
  }, [closing, saving.state, storedAny, onSaved, onClose]);
  useEffect(
    () => () => {
      for (const timer of timers.current.values()) window.clearTimeout(timer);
    },
    [],
  );

  const rulesOnDefaults =
    rulesEdit.reset || (read.state === "ready" && read.rulesDefault && !rulesEdit.edited);
  const stepsOnDefaults =
    stepsEdit.reset || (read.state === "ready" && read.stepsDefault && !stepsEdit.edited);
  const counts: Readonly<Record<Tab, number>> = {
    version: problems.version.length,
    rules: problems.rules.length + warnings.length,
    steps: problems.steps.length,
    session: 0,
  };
  const panelId = `${ids}-panel`;
  const appliedCommands =
    applied !== null && rows.some((r) => r.step.kind === "command") && tab !== "steps";
  const unsaved = firstWithProblems(problems) !== null;

  return (
    <Sheet
      testId="release-settings-dialog"
      busy={false}
      titleId={`${ids}-title`}
      wide
      onClose={close}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          close();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {t("releaseRun.settingsTitle")}
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        {read.state === "loading" && (
          <p className="label-dialog__hint" role="status">
            {t("releaseRun.loading")}
          </p>
        )}
        {read.state === "failed" && (
          <ErrorBar message={t("releaseRun.loadFailed")} testId="release-settings-failed" />
        )}
        {read.state === "ready" && version !== null && (
          <>
            <div className="release-setup__start" data-testid="release-setup">
              <label className="release-setup__inline release-setup__grow">
                <span>{t("releaseSetup.setupField")}</span>
                <select
                  className="input release-setup__grow"
                  value={setup}
                  aria-describedby={`${ids}-setup-hint`}
                  onChange={(event) => {
                    setSetup(event.target.value as SetupId);
                  }}
                  data-testid="release-setup-pick"
                >
                  {read.templates.setups.map((s) => (
                    <option key={s.id} value={s.id}>
                      {t(SETUP_TEXT[s.id])}
                    </option>
                  ))}
                </select>
              </label>
              <Button
                variant="secondary"
                onClick={() => {
                  apply(setup);
                }}
                data-testid="release-setup-apply"
              >
                {t("releaseSetup.apply")}
              </Button>
              <p className="label-dialog__hint release-setup__hint" id={`${ids}-setup-hint`}>
                {t(SETUP_HINT[setup])}
              </p>
              {applied !== null && (
                <p
                  className="label-dialog__hint release-setup__applied"
                  role="status"
                  data-testid="release-setup-applied"
                >
                  {t("releaseSetup.applied", { setup: t(SETUP_TEXT[applied]) })}
                  {appliedCommands && ` ${t("releaseSetup.appliedCommands")}`}
                </p>
              )}
            </div>
            <Tabs
              items={TABS.map((id) => ({
                id,
                label: t(TAB_TEXT[id]),
                ...(counts[id] > 0 ? { count: counts[id] } : {}),
                testId: `release-tab-${id}`,
              }))}
              selected={tab}
              onSelect={setTab}
              label={t("releaseRun.settingsTitle")}
              panelId={panelId}
              testId="release-settings-tabs"
            />
            <fieldset
              className="release-setup__body"
              id={panelId}
              role="tabpanel"
              data-testid="release-settings-panel"
              aria-labelledby={`tab-${tab}`}
            >
              {tab === "version" && (
                <VersionEditor
                  ids={`${ids}-version`}
                  value={version}
                  schemes={read.templates.schemes}
                  problems={problems.version}
                  prefixSuggestion={prefixSuggestion}
                  onChange={editVersion}
                />
              )}
              {tab === "rules" && (
                <>
                  {warnings.length > 0 && (
                    <div className="release-setup__warnings" data-testid="release-rules-warnings">
                      <p className="label-dialog__hint" role="status">
                        {t("releaseSetup.savedWithWarnings")}
                      </p>
                      {[...new Set(warnings.map(problemText))].map((text) => (
                        <p key={text} className="label-dialog__hint label-dialog__hint--error">
                          {text}
                        </p>
                      ))}
                    </div>
                  )}
                  <RulesEditor
                    ids={`${ids}-rules`}
                    rules={rules}
                    templates={read.templates.rules}
                    onDefaults={rulesOnDefaults}
                    problems={problems.rules}
                    onEdit={editRules}
                    onReset={() => {
                      // The core's defaults; shown as read when the repository had no own rules.
                      const defaults = read.rulesDefault
                        ? read.rules
                        : read.templates.rules.filter(
                            (r) => r.template === "follow_ups" || r.template === "urgent",
                          );
                      setRules(defaults);
                      setRulesEdit({ edited: false, reset: true });
                      setProblems((p) => ({ ...p, rules: [] }));
                      changed();
                      schedule("rules", true);
                    }}
                  />
                </>
              )}
              {tab === "steps" && (
                <StepsEditor
                  ids={`${ids}-steps`}
                  rows={rows}
                  onDefaults={stepsOnDefaults}
                  problems={problems.steps}
                  onEdit={editRows}
                  onReset={() => {
                    setRows(defaultSteps(read.templates).map(rowOf));
                    setStepsEdit({ edited: false, reset: true });
                    setProblems((p) => ({ ...p, steps: [] }));
                    changed();
                    schedule("steps", true);
                  }}
                />
              )}
              {tab === "session" && (
                <div className="release-setup__panel" data-testid="release-session">
                  <label className="label-dialog__field" htmlFor={`${ids}-task`}>
                    {t("releaseRun.taskLegend")}
                  </label>
                  <p className="label-dialog__hint release-setup__hint" id={`${ids}-task-hint`}>
                    {t("releaseSetup.taskHint")}
                  </p>
                  <textarea
                    dir="auto"
                    id={`${ids}-task`}
                    className="input label-dialog__body release-steps__task"
                    value={task}
                    maxLength={4000}
                    aria-describedby={`${ids}-task-hint`}
                    onChange={(event) => {
                      setTask(event.target.value);
                      changed();
                      schedule("session");
                    }}
                    data-testid="release-settings-task"
                  />
                  {coreTask(task, read.known).trim() !== read.defaultTask.trim() && (
                    <Button
                      variant="secondary"
                      className="release-steps__task-reset"
                      onClick={() => {
                        setTask(shownTask(read.defaultTask, read.known));
                        changed();
                        schedule("session", true);
                      }}
                      data-testid="release-settings-task-reset"
                    >
                      {t("releaseRun.taskReset")}
                    </Button>
                  )}
                </div>
              )}
            </fieldset>
          </>
        )}
        {unsaved ? (
          <p
            className="label-dialog__hint label-dialog__hint--error"
            role="status"
            data-testid="release-settings-unsaved"
          >
            {t("releaseSetup.notSaved")}
          </p>
        ) : (
          <SaveStatus
            state={saving.state}
            onRetry={saving.retry}
            testId="release-settings"
            message={t("releaseRun.saveFailed")}
          />
        )}
        <div className="label-dialog__actions">
          <Button
            variant="primary"
            type="submit"
            disabled={closing && saving.state !== "failed"}
            data-testid="release-settings-done"
          >
            {t("releaseSetup.done")}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}
