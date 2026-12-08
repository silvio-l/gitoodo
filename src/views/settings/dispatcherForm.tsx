// The dispatcher's form (#368) as a hook, so more than one settings page edits it (#2206): the
// dispatcher page its own fields, the coding agents page the worker pool and the agents'
// programs. Every change saves by itself (#935): switches, choices and pickers at once, typed
// values after a short pause, on leaving the field or on Return. Each save reads the stored form
// fresh and changes only its field, so two pages never undo each other's change. Leaving a page
// first saves what is typed and asks when a value was refused or a save failed (#1321).

import {
  use,
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import {
  dispatcherSettings,
  getSettings,
  dispatcherStatus,
  saveDispatcherSettings,
  saveSettings,
  type AutoTrusted,
  type DispatcherForm,
  type FieldError,
  type MergeMethod,
  type Problem,
} from "../../core/api";
import { withWorkerModel } from "../../core/aiModels";
import type { AgentKind, DispatcherStatusReply, Settings } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { fieldDescribedBy } from "../../ui/field";
import { PageLeave } from "./pageFooter";
import {
  errorsAfter,
  formWith,
  leaveBlock,
  problemText,
  shownAfter,
  withoutField,
} from "./dispatcher";
import { FolderButton } from "./FolderButton";
import { TEXT_SAVE_DELAY_MS } from "./autoSave";
import { useInstantSave } from "./SaveStatus";
import { sharesForm, type Shares } from "./workerPool";

export const PAGE = "settings-dispatcher";

export type TextField = Exclude<
  keyof DispatcherForm,
  | "merge_method"
  | "repo_merge_methods"
  | "projects_folders"
  | "worker_pool_enabled"
  | "agent_worker_limits"
  | "redistribute"
  | "pause_unknown_usage"
  | "follow_up_approval"
  | "resolver"
  | "replace_rebased"
>;

export function fieldId(field: keyof DispatcherForm): string {
  return `${PAGE}-${field.replaceAll("_", "-")}`;
}

export function problemMessage(problem: Problem): string {
  const { key, params } = problemText(problem);
  return t(key, params);
}

/** Ids for `aria-describedby`: the hint and, while refused, the error. */
export function describedBy(testId: string, hint: boolean, problem: Problem | undefined) {
  return fieldDescribedBy(
    hint ? `${testId}-hint` : undefined,
    problem === undefined ? undefined : `${testId}-error`,
  );
}

export function FieldErrorText({
  testId,
  problem,
}: {
  readonly testId: string;
  readonly problem: Problem | undefined;
}) {
  if (problem === undefined) return null;
  return (
    <span
      className="dispatcher-error"
      id={`${testId}-error`}
      role="alert"
      data-testid={`${testId}-error`}
    >
      {problemMessage(problem)}
    </span>
  );
}

export interface FieldProps {
  readonly field: TextField;
  readonly label: string;
  readonly hint: ReactNode;
  readonly value: string;
  readonly problem: Problem | undefined;
  /** A typed change; it saves after a pause, on blur or on Return. */
  readonly onChange: (field: TextField, value: string) => void;
  /** A finished change (a picked folder or chip); it saves at once. */
  readonly onCommit: (field: TextField, value: string) => void;
  /** Saves a typed change at once (blur, Return). */
  readonly onFlush: (field: TextField) => void;
}

/** Return saves a typed change at once instead of after the pause. */
export function flushOnEnter(field: TextField, onFlush: (field: TextField) => void) {
  return (event: KeyboardEvent) => {
    if (event.key === "Enter") {
      event.preventDefault();
      onFlush(field);
    }
  };
}

/** A text value with its label above and the hint below. */
export function TextInput({
  field,
  label,
  hint,
  value,
  problem,
  onChange,
  onCommit,
  onFlush,
  folder = false,
}: FieldProps & { readonly folder?: boolean }) {
  const testId = fieldId(field);
  const input = (
    <Input
      id={`${testId}-input`}
      type="text"
      autoComplete="off"
      autoCapitalize="off"
      spellCheck={false}
      value={value}
      aria-invalid={problem !== undefined}
      aria-describedby={describedBy(testId, true, problem)}
      onChange={(e) => {
        onChange(field, e.target.value);
      }}
      onBlur={() => {
        onFlush(field);
      }}
      onKeyDown={flushOnEnter(field, onFlush)}
      data-testid={`${testId}-input`}
    />
  );
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      {folder ? (
        <div className="folder-field">
          {input}
          <FolderButton
            testId={`${testId}-choose`}
            start={value}
            disabled={false}
            onPick={(path) => {
              onCommit(field, path);
            }}
          />
        </div>
      ) : (
        input
      )}
      <span className="wizard-hint" id={`${testId}-hint`}>
        {hint}
      </span>
      <FieldErrorText testId={testId} problem={problem} />
    </div>
  );
}

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | {
      readonly state: "ready";
      readonly stored: DispatcherForm;
      readonly methods: readonly MergeMethod[];
      readonly auto: readonly AutoTrusted[];
    };

export function useDispatcherForm(onBack: () => void, onSaved: (settings: Settings) => void) {
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [draft, setDraft] = useState<DispatcherForm | null>(null);
  const [errors, setErrors] = useState<readonly FieldError[]>([]);
  const [running, setRunning] = useState<DispatcherStatusReply["state"] | null>(null);
  const save = useInstantSave();
  // Fields holding typed text that is not stored yet (being typed, or refused): a stored reply
  // never replaces it. The latest draft for the save that runs after a pause.
  const editing = useRef(new Set<keyof DispatcherForm>());
  const latest = useRef<DispatcherForm | null>(null);
  const timers = useRef(new Map<keyof DispatcherForm, number>());
  const errorsNow = useRef<readonly FieldError[]>([]);
  // Why the way back waits for an answer (#1321), or `null` while it is free.
  const [leaving, setLeaving] = useState<{
    readonly reason: "refused" | "failed";
    readonly go: () => void;
  } | null>(null);
  const holdLeave = use(PageLeave);
  const mounted = useRef(true);
  useEffect(() => {
    latest.current = draft;
  }, [draft]);
  useEffect(() => {
    errorsNow.current = errors;
  }, [errors]);

  useEffect(() => {
    let live = true;
    dispatcherSettings().then(
      (settings) => {
        if (!live) return;
        setLoad({
          state: "ready",
          stored: settings.form,
          methods: settings.merge_methods,
          auto: settings.auto_trusted ?? [],
        });
        setDraft(settings.form);
      },
      () => {
        if (live) setLoad({ state: "failed" });
      },
    );
    // Only words when a change applies; without it the page still saves.
    dispatcherStatus().then(
      (status) => {
        if (live) setRunning(status.state);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  /** Saves one field now: on the form as stored now, so nothing else changes. */
  const commit = useCallback(
    <K extends keyof DispatcherForm>(field: K, value: DispatcherForm[K]) => {
      const timer = timers.current.get(field);
      if (timer !== undefined) window.clearTimeout(timer);
      timers.current.delete(field);
      save.run(field, async () => {
        const fresh = await dispatcherSettings();
        const reply = await saveDispatcherSettings(formWith(fresh.form, field, value));
        if (reply.outcome === "invalid") {
          // The typed value stays in the field with the reason; nothing was written.
          editing.current.add(field);
          setErrors((current) => errorsAfter(current, field, reply.errors));
          return;
        }
        // Typed on since this save started: the newer text stays and saves next.
        const now = latest.current?.[field];
        if (JSON.stringify(now) === JSON.stringify(value)) editing.current.delete(field);
        setErrors((current) => errorsAfter(current, field, []));
        setLoad({
          state: "ready",
          stored: reply.settings.form,
          methods: reply.settings.merge_methods,
          auto: reply.settings.auto_trusted ?? [],
        });
        setDraft((shown) =>
          shown === null
            ? reply.settings.form
            : shownAfter(reply.settings.form, shown, editing.current),
        );
      });
    },
    [save],
  );

  /**
   * Saves every typed value still waiting for its pause, now (#1321). Leaving the page must not
   * drop it: a click on the way back does not always move the focus out of the field first, so
   * its blur (which saves) may never come.
   */
  const flushPending = useCallback(() => {
    for (const field of [...timers.current.keys()]) {
      const value = latest.current?.[field];
      commit(field, value ?? "");
    }
  }, [commit]);
  const flushNow = useRef(flushPending);
  useEffect(() => {
    flushNow.current = flushPending;
  }, [flushPending]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      // The save queue outlives the page; the typed values still reach the file.
      flushNow.current();
    };
  }, []);

  /**
   * The way back (#1321): first everything typed saves, then the page goes back, unless a value
   * was refused or a save failed. Then it asks inline, and "Stay" keeps every edit in place.
   */
  const settled = save.settled;
  const leaveTo = useCallback(
    (go: () => void) => {
      flushNow.current();
      void settled().then((state) => {
        if (!mounted.current) return;
        const reason = leaveBlock(errorsNow.current, editing.current, state);
        if (reason === null) go();
        else setLeaving({ reason, go });
      });
    },
    [settled],
  );
  const leave = useCallback(() => {
    leaveTo(onBack);
  }, [leaveTo, onBack]);
  // The section list beside the page asks too before it opens another group.
  useEffect(() => holdLeave?.(leaveTo), [holdLeave, leaveTo]);
  const discard = (go: () => void) => {
    setLeaving(null);
    // Nothing left to save: the refused text goes with the page, the file keeps its values.
    for (const timer of timers.current.values()) window.clearTimeout(timer);
    timers.current.clear();
    editing.current.clear();
    go();
  };

  /**
   * Saves the worker agents' shares together (#963): one change moves all three, so they go in
   * one save on the form as stored now. The core names the agent with the largest share in the AI
   * settings too, so the settings are read again afterwards.
   */
  const commitShares = useCallback(
    (shares: Shares) => {
      const fields = sharesForm(shares);
      const names = Object.keys(fields) as (keyof DispatcherForm)[];
      setDraft((shown) => (shown === null ? shown : { ...shown, ...fields }));
      save.run("worker_pool", async () => {
        const fresh = await dispatcherSettings();
        const reply = await saveDispatcherSettings({
          ...fresh.form,
          ...fields,
          repo_merge_methods: [],
        });
        const others = (current: readonly FieldError[]) =>
          current.filter((e) => !names.includes(e.field as keyof DispatcherForm));
        if (reply.outcome === "invalid") {
          setErrors((current) => [...others(current), ...reply.errors]);
          return;
        }
        setErrors(others);
        setLoad({
          state: "ready",
          stored: reply.settings.form,
          methods: reply.settings.merge_methods,
          auto: reply.settings.auto_trusted ?? [],
        });
        setDraft((shown) =>
          shown === null
            ? reply.settings.form
            : shownAfter(reply.settings.form, shown, editing.current),
        );
        onSaved(await getSettings());
      });
    },
    [save, onSaved],
  );

  /** The model of one agent's workers, in the AI settings (#963). */
  const commitModel = useCallback(
    (kind: AgentKind, model: string, current: Settings) => {
      save.run(`model-${kind}`, async () => {
        const ai = current.ai ?? { language: "app", custom_language: "" };
        onSaved(await saveSettings({ ...current, ai: withWorkerModel(ai, kind, model) }));
      });
    },
    [save, onSaved],
  );

  const edit = <K extends keyof DispatcherForm>(field: K, value: DispatcherForm[K]) => {
    setLeaving(null);
    setDraft((shown) => (shown === null ? shown : { ...shown, [field]: value }));
    setErrors((current) => withoutField(current, field));
  };

  const onChange = (field: TextField, value: string) => {
    edit(field, value);
    editing.current.add(field);
    const timer = timers.current.get(field);
    if (timer !== undefined) window.clearTimeout(timer);
    timers.current.set(
      field,
      window.setTimeout(() => {
        commit(field, value);
      }, TEXT_SAVE_DELAY_MS),
    );
  };
  const onFlush = (field: TextField) => {
    if (!timers.current.has(field)) return;
    const value = latest.current?.[field];
    commit(field, value ?? "");
  };
  const onCommit = <K extends keyof DispatcherForm>(field: K, value: DispatcherForm[K]) => {
    edit(field, value);
    commit(field, value);
  };

  return {
    load,
    draft,
    errors,
    running,
    save,
    leaving,
    setLeaving,
    leave,
    leaveTo,
    discard,
    commitShares,
    commitModel,
    onChange,
    onFlush,
    onCommit,
  };
}

/**
 * The inline question when leaving would drop an edit (#1321): stay (keeps every edit, the
 * default), try the failed save again, or go back without the edit. Sits at the top of the page,
 * under the back link that was clicked.
 */
export function LeavePrompt({
  reason,
  onStay,
  onRetry,
  onDiscard,
}: {
  readonly reason: "refused" | "failed";
  readonly onStay: () => void;
  readonly onRetry: () => void;
  readonly onDiscard: () => void;
}) {
  const stay = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    stay.current?.focus();
  }, []);
  const testId = `${PAGE}-leave`;
  return (
    <div
      className="dispatcher-leave"
      role="alertdialog"
      aria-labelledby={`${testId}-text`}
      data-testid={testId}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          onStay();
        }
      }}
    >
      <p className="dispatcher-leave__text" id={`${testId}-text`}>
        {t(
          reason === "refused"
            ? "settings.dispatcherLeaveRefused"
            : "settings.dispatcherLeaveFailed",
        )}
      </p>
      <div className="dispatcher-leave__actions">
        <Button variant="primary" ref={stay} onClick={onStay} data-testid={`${testId}-stay`}>
          {t("settings.dispatcherLeaveStay")}
        </Button>
        {reason === "failed" && (
          <Button variant="secondary" onClick={onRetry} data-testid={`${testId}-retry`}>
            {t("settings.retry")}
          </Button>
        )}
        <Button variant="secondary" onClick={onDiscard} data-testid={`${testId}-discard`}>
          {t("settings.dispatcherLeaveDiscard")}
        </Button>
      </div>
    </div>
  );
}
