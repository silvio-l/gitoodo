// Dispatcher settings (#368): the `dispatch` block and trusted authors of orchestration.json.
// The core parses and validates the typed values (the daemon's own rules) and only writes a valid
// file; this page shows each refusal at its field. Every change saves by itself (#935): switches,
// choices and pickers at once, typed values after a short pause, on leaving the field or on
// Return. Each save reads the stored form fresh and changes only its field, through the app's
// config write (`CONFIG_WRITE` in the Tauri layer). Per-repository settings are in the
// repository's own settings (#926); here are the defaults and what is the same for all.

import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  quietTrustedAuthors,
  type AutoTrusted,
  type DispatcherForm,
  type FieldError,
  type MergeMethod,
  type Problem,
} from "../../core/api";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { AdvancedSection } from "./AdvancedSection";
import { Page, Switch, type PageProps } from "./GeneralPages";
import {
  MERGE_LABELS,
  applyNote,
  errorsByField,
  hiddenErrors,
  ownFolder,
  quietListed,
  withoutLogin,
} from "./dispatcher";
import {
  FieldErrorText,
  LeavePrompt,
  PAGE,
  TextInput,
  describedBy,
  fieldId,
  flushOnEnter,
  problemMessage,
  useDispatcherForm,
  type FieldProps,
  type TextField,
} from "./dispatcherForm";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { Picker, type PickerLook } from "../../ui/Picker";
import { splitLegacy } from "../../ui/pickerModel";
import { useCandidates, type CandidateState } from "../../state/candidates";
import { useSync } from "../../state/sync";
import { FolderButton } from "./FolderButton";
import { CloneFolderInfo } from "./CloneFolderInfo";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { SectionHeader } from "../../ui/SectionHeader";
import { listLines, sameList } from "./autoSave";
import { SaveStatus, useTextCommit } from "./SaveStatus";
import { OrchestratorOnlyNote } from "./OrchestratorOnlyNote";
import { entryLink, entryWaitsForOrchestrator } from "./structure";
import { useRouter } from "../../state/router";

/** Fields set up once and rarely changed; they sit in the collapsed "Advanced" section (#426). */
const ADVANCED_FIELDS: readonly (keyof DispatcherForm)[] = [
  "clone_root",
  "worktree_root",
  "projects_folders",
  "trusted_authors",
];

/** A whole number with the label left and a narrow field right, like the overview's days. */
function NumberField({
  field,
  label,
  hint,
  value,
  problem,
  onChange,
  onFlush,
  unit,
}: Omit<FieldProps, "onCommit"> & {
  readonly unit?: string;
}) {
  const testId = fieldId(field);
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
          className="leitstand-days__input"
          type="text"
          inputMode="numeric"
          autoComplete="off"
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
        {unit !== undefined && (
          <span className="leitstand-days__unit" aria-hidden="true">
            {unit}
          </span>
        )}
      </span>
      <FieldErrorText testId={testId} problem={problem} />
    </div>
  );
}

/**
 * A value chosen from the forge (#728): one branch, or several logins as chips. The form keeps
 * the stored text, so legacy comma or blank separated lists turn into chips on their own.
 */
function PickField({
  field,
  label,
  hint,
  value,
  problem,
  onCommit,
  candidates,
  look,
  multiple = false,
  placeholder,
}: FieldProps & {
  readonly candidates: CandidateState;
  readonly look: PickerLook;
  readonly multiple?: boolean;
  readonly placeholder: string;
}) {
  const testId = fieldId(field);
  const values = multiple ? splitLegacy(value, true) : value.trim() === "" ? [] : [value.trim()];
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      <Picker
        id={`${testId}-input`}
        testId={`${testId}-picker`}
        look={look}
        multiple={multiple}
        values={values}
        options={candidates.options}
        loading={candidates.loading}
        failed={candidates.failed}
        notice={candidates.notice}
        onSearch={candidates.search}
        searching={candidates.searching}
        placeholder={placeholder}
        invalid={problem !== undefined}
        describedBy={describedBy(testId, true, problem)}
        onChange={(next) => {
          onCommit(field, next.join(", "));
        }}
      />
      <span className="wizard-hint" id={`${testId}-hint`}>
        {hint}
      </span>
      <FieldErrorText testId={testId} problem={problem} />
    </div>
  );
}

/** The default merge style (#926): it applies wherever a repository has no style of its own. */
function MergeField({
  methods,
  value,
  problem,
  onPick,
}: {
  readonly methods: readonly MergeMethod[];
  readonly value: MergeMethod;
  readonly problem: Problem | undefined;
  readonly onPick: (method: MergeMethod) => void;
}) {
  const testId = `${PAGE}-merge`;
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <span className="wizard-label" aria-hidden="true">
        {t("repoSettings.mergeDefaultLabel")}
      </span>
      <div className="settings-segments-frame">
        <fieldset
          className="settings-segments settings-segments--pairs"
          aria-describedby={describedBy(testId, true, problem)}
          data-testid={`${testId}-options`}
        >
          <legend className="visually-hidden">{t("repoSettings.mergeDefaultLabel")}</legend>
          {methods.map((method) => (
            <label key={method} className="settings-segment" data-testid={`${testId}-${method}`}>
              <input
                className="visually-hidden"
                type="radio"
                name={`${testId}-method`}
                checked={method === value}
                onChange={() => {
                  onPick(method);
                }}
                data-testid={`${testId}-${method}-input`}
              />
              <span>{t(MERGE_LABELS[method])}</span>
            </label>
          ))}
        </fieldset>
      </div>
      <span className="wizard-hint" id={`${testId}-hint`}>
        {t("repoSettings.mergeDefaultHint")}
      </span>
      <FieldErrorText testId={testId} problem={problem} />
    </div>
  );
}

export function DispatcherPage({ onBack, settings, onSaved, focusSection }: PageProps) {
  const form = useDispatcherForm(onBack, onSaved);
  const { load, draft, errors, running, save, leaving, setLeaving, leave, leaveTo, discard } = form;
  const { onChange, onFlush, onCommit } = form;
  const { openSettingsAt } = useRouter();
  const note = applyNote(running);
  return (
    <Page
      page="dispatcher"
      title={t("settings.dispatcher")}
      hint={t("settings.dispatcherHint")}
      onBack={leave}
    >
      {entryWaitsForOrchestrator("dispatcher", settings.app_mode) && (
        <OrchestratorOnlyNote
          testId={`${PAGE}-orchestrator-only`}
          onOpenMode={() => {
            leaveTo(() => {
              openSettingsAt(entryLink("mode"));
            });
          }}
        />
      )}
      {leaving !== null && (
        <LeavePrompt
          reason={leaving.reason}
          onStay={() => {
            setLeaving(null);
          }}
          onRetry={() => {
            setLeaving(null);
            save.retry();
          }}
          onDiscard={() => {
            discard(leaving.go);
          }}
        />
      )}
      {load.state === "loading" && (
        <EmptyState role="status" data-testid={`${PAGE}-loading`}>
          {t("settings.dispatcherLoading")}
        </EmptyState>
      )}
      {load.state === "failed" && (
        <ErrorBar message={t("settings.dispatcherLoadFailed")} testId={`${PAGE}-load-error`} />
      )}
      {load.state === "ready" && draft !== null && (
        <DispatcherFormView
          focusAuthors={focusSection === "authors"}
          onOpenAgents={() => {
            leaveTo(() => {
              openSettingsAt(entryLink("codingAgents"));
            });
          }}
          draft={draft}
          stored={load.stored}
          methods={load.methods}
          auto={load.auto}
          errors={errors}
          onChange={onChange}
          onFlush={onFlush}
          onCommit={onCommit}
        />
      )}
      {load.state === "ready" && (
        <SaveStatus
          state={save.state}
          onRetry={save.retry}
          testId={PAGE}
          message={t("settings.dispatcherSaveFailed")}
          note={note === null ? undefined : t(note)}
        />
      )}
    </Page>
  );
}

const AUTO_ROLE = {
  own: "settings.dispatcherAutoOwn",
  worker: "settings.dispatcherAutoSystem",
  earlier: "settings.dispatcherAutoSystem",
} as const satisfies Record<AutoTrusted["role"], MessageKey>;

/**
 * "Trusted automatically: alex (your account), gitoodo-worker (worker account)" (#337): the
 * logins the core trusts without a list entry.
 */
/** "dein Konto · immer vertrauenswürdig" or "Systemkonto · immer vertrauenswürdig" (#1511). */
function autoBadge(role: AutoTrusted["role"]): string {
  return t("settings.dispatcherAlwaysTrusted", { role: t(AUTO_ROLE[role]) });
}

function Section({
  id,
  title,
  children,
}: {
  readonly id: string;
  readonly title: string;
  readonly children: ReactNode;
}) {
  const testId = `${PAGE}-${id}`;
  return (
    <section className="settings-section" aria-labelledby={`${testId}-title`} data-testid={testId}>
      <SectionHeader title={title} id={`${testId}-title`} />
      <Card as="ul">{children}</Card>
    </section>
  );
}

function DispatcherFormView({
  focusAuthors,
  onOpenAgents,
  draft,
  stored,
  methods,
  auto,
  errors,
  onChange,
  onFlush,
  onCommit,
}: {
  /** Opened from an approval card (#916): the trusted authors open and in view. */
  readonly focusAuthors: boolean;
  /** Opens the coding agents page, which holds the worker agents (#2206). */
  readonly onOpenAgents: () => void;
  readonly draft: DispatcherForm;
  readonly stored: DispatcherForm;
  readonly methods: readonly MergeMethod[];
  /** Trusted without being listed (#337); shown, not editable. */
  readonly auto: readonly AutoTrusted[];
  readonly errors: readonly FieldError[];
  readonly onChange: (field: TextField, value: string) => void;
  readonly onFlush: (field: TextField) => void;
  readonly onCommit: <K extends keyof DispatcherForm>(field: K, value: DispatcherForm[K]) => void;
}) {
  const problems = errorsByField(errors);
  const hidden = hiddenErrors(errors);
  const [advancedOpen, setAdvancedOpen] = useState(focusAuthors);
  useEffect(() => {
    if (!focusAuthors) return;
    const input = document.getElementById(`${fieldId("trusted_authors")}-input`);
    document.querySelector(`[data-testid="${PAGE}-authors"]`)?.scrollIntoView({ block: "start" });
    input?.focus({ preventScroll: true });
  }, [focusAuthors]);
  // A refused field must not hide behind the collapsed section.
  const advancedProblem = ADVANCED_FIELDS.some((field) => problems[field] !== undefined);
  const { accounts } = useSync();
  // Trusted authors come from every connected account.
  const accountScopes = useMemo(
    () => accounts.map((a) => ({ account: a.id, repo: null })),
    [accounts],
  );
  const people = useCandidates(accountScopes, "people");
  // Stored entries that no longer act in any repository (#943); asked once per saved list.
  const storedTrusted = stored.trusted_authors;
  const [quiet, setQuiet] = useState<{
    readonly of: string;
    readonly logins: readonly string[];
  } | null>(null);
  useEffect(() => {
    const logins = splitLegacy(storedTrusted, true);
    if (logins.length === 0) return;
    let live = true;
    quietTrustedAuthors(logins).then(
      (found) => {
        if (live) setQuiet({ of: storedTrusted, logins: found });
      },
      () => {
        // Unknown shows nothing rather than a guess.
        if (live) setQuiet(null);
      },
    );
    return () => {
      live = false;
    };
  }, [storedTrusted]);
  // An answer for an earlier saved list does not count.
  const quietShown =
    quiet?.of === storedTrusted ? quietListed(draft.trusted_authors, quiet.logins) : [];
  const props = (field: TextField) => ({
    field,
    value: draft[field] ?? "50",
    problem: problems[field],
    onChange,
    onFlush,
    onCommit,
  });
  return (
    <div className="dispatcher-form" data-testid={`${PAGE}-form`}>
      <Section id="workers" title={t("settings.dispatcherWorkers")}>
        <li className="leitstand-repo">
          <NumberField
            {...props("max_workers")}
            label={t("settings.dispatcherMaxWorkers")}
            hint={t("settings.dispatcherMaxWorkersHint")}
          />
        </li>
        <li className="leitstand-repo">
          <NumberField
            {...props("usage_threshold_percent")}
            label={t("settings.dispatcherUsage")}
            hint={t("settings.dispatcherUsageHint")}
            unit={t("settings.dispatcherPercent")}
          />
        </li>
        {/* The default for every repository without its own choice; absent in older cores. */}
        {(stored.follow_up_approval ?? null) !== null && (
          <li>
            <Switch
              testId={`${PAGE}-follow-up-approval`}
              label={t("repoSettings.followUpDefaultLabel")}
              hint={t("repoSettings.followUpDefaultHint")}
              checked={draft.follow_up_approval === true}
              disabled={false}
              onChange={(value) => {
                onCommit("follow_up_approval", value);
              }}
            />
          </li>
        )}
        {/* Stuck issues get one attempt of the resolver first; absent in older cores. */}
        {(stored.resolver ?? null) !== null && (
          <li>
            <Switch
              testId={`${PAGE}-resolver`}
              label={t("settings.dispatcherResolver")}
              hint={t("settings.dispatcherResolverHint")}
              checked={draft.resolver !== false}
              disabled={false}
              onChange={(value) => {
                onCommit("resolver", value);
              }}
            />
          </li>
        )}
        {/* A rebase onto a base that moved on again replaces without asking; absent in older cores. */}
        {(stored.replace_rebased ?? null) !== null && (
          <li>
            <Switch
              testId={`${PAGE}-replace-rebased`}
              label={t("settings.dispatcherReplaceRebased")}
              hint={t("settings.dispatcherReplaceRebasedHint")}
              checked={draft.replace_rebased !== false}
              disabled={false}
              onChange={(value) => {
                onCommit("replace_rebased", value);
              }}
            />
          </li>
        )}
      </Section>
      {/* The worker agents, their shares, models and programs are on the coding agents page
          (#2206): one place for every agent. */}
      <section className="settings-section" data-testid={`${PAGE}-agents`}>
        <SectionHeader title={t("agentsPage.workersOnAgents")} id={`${PAGE}-agents-title`} />
        <Card>
          <p className="settings-switch__hint">{t("agentsPage.workersOnAgentsHint")}</p>
          <div className="wizard-actions wizard-actions--start">
            <Button variant="secondary" onClick={onOpenAgents} data-testid={`${PAGE}-agents-open`}>
              {t("agentsPage.open")}
            </Button>
          </div>
        </Card>
      </section>
      <Section id="git" title={t("settings.dispatcherGit")}>
        <li>
          <MergeField
            methods={methods}
            value={draft.merge_method}
            problem={problems.merge_method}
            onPick={(method) => {
              onCommit("merge_method", method);
            }}
          />
        </li>
      </Section>
      <AdvancedSection
        testId={`${PAGE}-advanced`}
        open={advancedOpen || advancedProblem}
        onToggle={setAdvancedOpen}
      >
        <Section id="folders" title={t("settings.dispatcherGit")}>
          <li>
            <TextInput
              {...props("clone_root")}
              folder
              label={t("settings.dispatcherCloneRoot")}
              hint={
                ownFolder(draft.clone_root)
                  ? t("settings.dispatcherCloneRootOwn")
                  : t("settings.dispatcherCloneRootHint")
              }
            />
            <CloneFolderInfo
              stored={stored.clone_root}
              draft={draft.clone_root}
              testId={`${PAGE}-clone-root-info`}
            />
          </li>
          <li>
            <TextInput
              {...props("worktree_root")}
              folder
              label={t("settings.dispatcherWorktreeRoot")}
              hint={t("settings.dispatcherWorktreeRootHint")}
            />
          </li>
          <li>
            <FoldersField
              stored={stored.projects_folders ?? []}
              onCommit={(folders) => {
                onCommit("projects_folders", folders);
              }}
            />
          </li>
        </Section>
        <Section id="authors" title={t("settings.dispatcherAuthors")}>
          {auto.length > 0 && (
            <li className="wizard-field dispatcher-card-row" data-testid={`${PAGE}-auto-trusted`}>
              <p className="wizard-label">{t("settings.dispatcherAutoTitle")}</p>
              {/* Fixed entries (#1511): removing a login from the list above never untrusts them. */}
              <ul className="dispatcher-quiet">
                {auto.map(({ login, role }) => (
                  <li
                    key={login}
                    className="dispatcher-quiet__entry"
                    data-testid={`${PAGE}-auto-trusted-${login}`}
                  >
                    <span className="dispatcher-quiet__login" dir="ltr" title={login}>
                      {login}
                    </span>
                    <span className="dispatcher-quiet__badge">{autoBadge(role)}</span>
                  </li>
                ))}
              </ul>
              <span className="wizard-hint">{t("settings.dispatcherAutoHint")}</span>
            </li>
          )}
          <li>
            <PickField
              {...props("trusted_authors")}
              label={t("settings.dispatcherTrusted")}
              hint={t("settings.dispatcherTrustedHint")}
              candidates={people}
              look="person"
              multiple
              placeholder={t("picker.placeholderPeople")}
            />
          </li>
          {quietShown.length > 0 && (
            <li className="wizard-field dispatcher-card-row" data-testid={`${PAGE}-quiet`}>
              <ul className="dispatcher-quiet">
                {quietShown.map((login) => (
                  <li
                    key={login}
                    className="dispatcher-quiet__entry"
                    data-testid={`${PAGE}-quiet-${login}`}
                  >
                    <span className="dispatcher-quiet__login" dir="ltr" title={login}>
                      {login}
                    </span>
                    <span className="dispatcher-quiet__badge">{t("settings.dispatcherQuiet")}</span>
                    <Button
                      variant="secondary"
                      className="dispatcher-quiet__remove"
                      aria-label={t("picker.remove", { value: login })}
                      onClick={() => {
                        onCommit("trusted_authors", withoutLogin(draft.trusted_authors, login));
                      }}
                      data-testid={`${PAGE}-quiet-remove-${login}`}
                    >
                      {t("settings.dispatcherQuietRemove")}
                    </Button>
                  </li>
                ))}
              </ul>
              <span className="wizard-hint">{t("settings.dispatcherQuietHint")}</span>
            </li>
          )}
        </Section>
      </AdvancedSection>
      {hidden.map((e) => (
        <ErrorBar
          key={e.field}
          message={t("settings.dispatcherHidden", {
            field: `dispatch.${e.field}`,
            problem: problemMessage(e.problem),
          })}
          testId={`${PAGE}-hidden-${e.field.replaceAll("_", "-")}`}
        />
      ))}
    </div>
  );
}

/**
 * The projects folders searched for existing copies (#427): one setting for every repository,
 * one folder per line; it saves after a pause in typing and at once when a folder is picked.
 */
function FoldersField({
  stored,
  onCommit,
}: {
  readonly stored: readonly string[];
  readonly onCommit: (folders: string[]) => void;
}) {
  const testId = `${PAGE}-projects-folders`;
  const field = useTextCommit({
    stored: stored.join("\n"),
    multiline: true,
    onCommit: (text) => {
      const folders = listLines(text);
      if (sameList(folders, stored)) return "unchanged";
      onCommit(folders);
      return "saved";
    },
  });
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {t("repoDetail.foldersTitle")}
      </label>
      <textarea
        id={`${testId}-input`}
        className="input input--mono repo-detail__folders"
        rows={3}
        spellCheck={false}
        value={field.value}
        aria-describedby={`${testId}-hint`}
        onChange={(e) => {
          field.onChange(e.target.value);
        }}
        onBlur={field.onBlur}
        data-testid={`${testId}-input`}
      />
      <span className="wizard-hint" id={`${testId}-hint`}>
        {t("repoDetail.foldersHint")}
      </span>
      <div className="wizard-actions wizard-actions--start">
        <FolderButton
          testId={`${testId}-add`}
          start={field.value.split("\n").at(-1)?.trim() ?? ""}
          disabled={false}
          add
          onPick={(path) => {
            const folders = listLines(field.value);
            if (folders.includes(path)) return;
            field.reset();
            onCommit([...folders, path]);
          }}
        />
      </div>
    </div>
  );
}
