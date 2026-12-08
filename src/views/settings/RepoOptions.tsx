// Config-only options of one repository (#569), in its repository settings (#926): the human
// whose questions get assigned, the routing rules by label (#704) and the spec link (questions),
// and how its workers run (release-gate review H1), whether they may propose follow-up issues
// (spec 8.3) and whether each one waits for approval first (off by default), whether they may use
// sub-agents (#952) and which MCP servers they may load, the context optimisation of its context
// files with their token count (#2241), the git-ignored checkout files every worktree gets as a
// private copy, and the language on the forge (#980).
// Every change saves at once (#935), a text field when it is left.

import { useEffect, useMemo, useState } from "react";
import {
  getSettings,
  repoOptions,
  repoWorktreeFilesMissing,
  repoWorktreeFilesSuggested,
  setRepoFollowUpApproval,
  setRepoForgeLanguage,
  setRepoCheckoutFiles,
  setRepoContextOptimization,
  setRepoOptions,
  setRepoRoutes,
  setRepoTriage,
  setRepoTriageBacklog,
  setRepoTriageRules,
  setRepoWorkerFollowUps,
  setRepoWorkerMcpServers,
  setRepoWorktreeFiles,
  setRepoWorkerPermissions,
  setRepoWorkerSubAgents,
  type Problem,
  type RepoOptions,
  type RouteProblem,
} from "../../core/api";
import type { ForgeLanguage } from "../../core/types";
import { lang, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { Picker } from "../../ui/Picker";
import { useCandidates } from "../../state/candidates";
import { useRouter } from "../../state/router";
import { TriageRulesField } from "./TriageRules";
import { fieldDescribedBy } from "../../ui/field";
import { problemText } from "./dispatcher";
import { RepoContextPanel } from "./RepoContext";
import { CheckoutFilesSection, useCheckoutSurvey } from "./CheckoutFilesSection";
import { forgeLanguageLabel, forgeLanguageOptions, Switch } from "./GeneralPages";
import { SaveStatus, useInstantSave, useTextCommit } from "./SaveStatus";
import {
  MAX_ROUTES,
  addRow,
  incompleteRow,
  problemAt,
  removeRow,
  routesOf,
  rowsOf,
  sameRoutes,
  updateRow,
  type RouteRow,
} from "./routesModel";
import {
  MAX_WORKTREE_FILES,
  MAX_WORKTREE_PATH,
  checkWorktreeFiles,
  shortPath,
  type WorktreeFilesProblem,
} from "./worktreeFiles";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly saved: RepoOptions };

/** The repo's stored options, read once per repo. */
function useRepoOptions(account: string, repo: string) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  useEffect(() => {
    let live = true;
    repoOptions(account, repo).then(
      (options) => {
        if (live) setLoaded({ state: "ready", saved: options });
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
  return <ErrorBar message={t("repoDetail.optionsFailed")} testId={`${testId}-load-error`} />;
}

function text(problem: Problem): string {
  const { key, params } = problemText(problem);
  return t(key, params);
}

/** Who answers the repo's questions: its human, rules by label and the spec link. */
export function RepoQuestionsPanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useRepoOptions(account, repo);
  const [human, setHuman] = useState<string | null>(null);
  const [specLink, setSpecLink] = useState<boolean | null>(null);
  const [routes, setRoutes] = useState<readonly RouteRow[] | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [routeProblem, setRouteProblem] = useState<RouteProblem | null>(null);
  const save = useInstantSave();
  const scope = useMemo(() => [{ account, repo }], [account, repo]);
  const people = useCandidates(scope, "people");
  const labels = useCandidates(scope, "labels");

  if (loaded.state !== "ready") return <LoadState loaded={loaded} testId={testId} />;
  const saved = loaded.saved;
  const shownHuman = human ?? saved.human ?? "";
  const shownSpecLink = specLink ?? saved.label_spec_link;
  const rows = routes ?? rowsOf(saved.routes);

  // Human and spec link share one command; release planning is read fresh, so this never turns
  // the switch in "Releases" back.
  const saveOptions = (nextHuman: string, nextSpecLink: boolean) => {
    setProblem(null);
    save.run("options", async () => {
      const { releases } = await repoOptions(account, repo);
      const wanted = nextHuman.trim();
      const result = await setRepoOptions(
        account,
        repo,
        wanted === "" ? null : wanted,
        releases,
        nextSpecLink,
      );
      if (result.outcome === "invalid") {
        setProblem(result.problem);
        return;
      }
      setLoaded((now) =>
        now.state === "ready"
          ? {
              state: "ready",
              saved: {
                ...now.saved,
                human: result.options.human,
                label_spec_link: result.options.label_spec_link,
              },
            }
          : now,
      );
      setHuman(null);
      setSpecLink(null);
    });
  };

  // A rule saves once its label and its person are both set; a half-filled row waits (#935).
  const changeRoutes = (next: readonly RouteRow[]) => {
    setRoutes(next);
    setRouteProblem(null);
    if (incompleteRow(next) !== null || sameRoutes(next, saved.routes)) return;
    save.run("routes", async () => {
      const result = await setRepoRoutes(account, repo, routesOf(next));
      if (result.outcome === "invalid") {
        setRouteProblem(result.problem);
        return;
      }
      setLoaded((now) =>
        now.state === "ready"
          ? { state: "ready", saved: { ...now.saved, routes: result.routes } }
          : now,
      );
    });
  };

  const humanId = `${testId}-human`;
  const routeError = routeProblem === null ? null : problemAt(rows, routeProblem);
  const waiting = incompleteRow(rows);

  return (
    <div className="repo-options" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <label className="wizard-label" htmlFor={`${humanId}-input`}>
          {t("repoDetail.humanLabel")}
        </label>
        <Picker
          id={`${humanId}-input`}
          testId={humanId}
          look="person"
          values={shownHuman.trim() === "" ? [] : [shownHuman.trim()]}
          options={people.options}
          loading={people.loading}
          failed={people.failed}
          notice={people.notice}
          onSearch={people.search}
          searching={people.searching}
          placeholder={t("picker.placeholderPeople")}
          invalid={problem !== null}
          describedBy={fieldDescribedBy(
            `${humanId}-hint`,
            problem === null ? undefined : `${humanId}-error`,
          )}
          onChange={(next) => {
            const value = next[0] ?? "";
            setHuman(value);
            saveOptions(value, shownSpecLink);
          }}
        />
        <span className="wizard-hint" id={`${humanId}-hint`}>
          {t("repoDetail.humanHint")}
        </span>
        {problem !== null && (
          <span
            className="dispatcher-error"
            id={`${humanId}-error`}
            role="alert"
            data-testid={`${humanId}-error`}
          >
            {text(problem)}
          </span>
        )}
      </div>
      <fieldset className="repo-routes" data-testid={`${testId}-routes`}>
        <legend className="wizard-label">{t("repoDetail.routesLabel")}</legend>
        <p className="wizard-hint" id={`${testId}-routes-hint`}>
          {t("repoDetail.routesHint")}
        </p>
        {rows.map((row, index) => {
          const rowId = `${testId}-route-${String(row.key)}`;
          const errorAt = routeError?.key === row.key ? routeError.field : null;
          return (
            <div
              key={row.key}
              className="repo-routes__row"
              role="group"
              aria-label={t("repoDetail.routeRow", { number: index + 1 })}
              data-testid={rowId}
            >
              <div className="repo-routes__field">
                <label className="repo-routes__caption" htmlFor={`${rowId}-label-input`}>
                  {t("repoDetail.routeLabel")}
                </label>
                <Picker
                  id={`${rowId}-label-input`}
                  testId={`${rowId}-label`}
                  look="label"
                  values={row.label.trim() === "" ? [] : [row.label]}
                  options={labels.options}
                  loading={labels.loading}
                  failed={labels.failed}
                  placeholder={t("picker.placeholderLabels")}
                  invalid={errorAt === "label"}
                  describedBy={errorAt === "label" ? `${rowId}-error` : undefined}
                  onChange={(next) => {
                    changeRoutes(updateRow(rows, row.key, { label: next[0] ?? "" }));
                  }}
                />
              </div>
              <div className="repo-routes__field">
                <label className="repo-routes__caption" htmlFor={`${rowId}-to-input`}>
                  {t("repoDetail.routeTo")}
                </label>
                <Picker
                  id={`${rowId}-to-input`}
                  testId={`${rowId}-to`}
                  look="person"
                  values={row.to.trim() === "" ? [] : [row.to]}
                  options={people.options}
                  loading={people.loading}
                  failed={people.failed}
                  notice={people.notice}
                  onSearch={people.search}
                  searching={people.searching}
                  placeholder={t("picker.placeholderPeople")}
                  invalid={errorAt === "to"}
                  describedBy={errorAt === "to" ? `${rowId}-error` : undefined}
                  onChange={(next) => {
                    changeRoutes(updateRow(rows, row.key, { to: next[0] ?? "" }));
                  }}
                />
              </div>
              <Button
                variant="secondary"
                className="repo-routes__remove"
                aria-label={t("repoDetail.routeRemove", { number: index + 1 })}
                title={t("repoDetail.routeRemove", { number: index + 1 })}
                onClick={() => {
                  changeRoutes(removeRow(rows, row.key));
                }}
                data-testid={`${rowId}-remove`}
              >
                <Icon name="remove" />
              </Button>
              {errorAt !== null && routeProblem !== null && (
                <span
                  className="dispatcher-error repo-routes__error"
                  id={`${rowId}-error`}
                  role="alert"
                  data-testid={`${rowId}-error`}
                >
                  {text(routeProblem.problem)}
                </span>
              )}
              {waiting === row.key && errorAt === null && (
                <span
                  className="settings-switch__hint repo-routes__error"
                  data-testid={`${rowId}-waiting`}
                >
                  {t("repoSettings.routeIncomplete")}
                </span>
              )}
            </div>
          );
        })}
        <Button
          variant="secondary"
          disabled={rows.length >= MAX_ROUTES}
          onClick={() => {
            setRoutes(addRow(rows));
          }}
          data-testid={`${testId}-route-add`}
        >
          <Icon name="plus" />
          {t("repoDetail.routeAdd")}
        </Button>
      </fieldset>
      <Switch
        testId={`${testId}-spec-link`}
        label={t("repoDetail.labelSpecLinkLabel")}
        hint={t("repoDetail.labelSpecLinkHint")}
        checked={shownSpecLink}
        disabled={false}
        onChange={(on) => {
          setSpecLink(on);
          saveOptions(shownHuman, on);
        }}
      />
      <SaveStatus state={save.state} onRetry={save.retry} testId={testId} />
    </div>
  );
}

/** How the repo's workers run: guarded, follow-up issues and sub-agents. */
/**
 * "Workers may propose follow-up issues" and, right under it and only while that is on, whether
 * each follow-up waits for approval first. The first one's hint names the wait only while there is
 * one.
 */
export function FollowUpSwitches({
  testId,
  saved,
  onFollowUps,
  onApproval,
}: {
  readonly testId: string;
  readonly saved: Pick<RepoOptions, "worker_follow_ups" | "follow_up_approval">;
  readonly onFollowUps: (on: boolean) => void;
  readonly onApproval: (on: boolean) => void;
}) {
  const approval = saved.worker_follow_ups && saved.follow_up_approval === true;
  return (
    <>
      <Switch
        testId={`${testId}-worker-follow-ups`}
        label={t("repoDetail.workerFollowUpsLabel")}
        hint={t(
          approval ? "repoDetail.workerFollowUpsHintApproval" : "repoDetail.workerFollowUpsHint",
        )}
        checked={saved.worker_follow_ups}
        disabled={false}
        onChange={onFollowUps}
      />
      {saved.worker_follow_ups && (
        <div className="repo-options__sub" data-testid={`${testId}-follow-up-approval-row`}>
          <Switch
            testId={`${testId}-follow-up-approval`}
            label={t("repoSettings.followUpApprovalLabel")}
            hint={t("repoSettings.followUpApprovalHint")}
            checked={approval}
            disabled={false}
            onChange={onApproval}
          />
        </div>
      )}
    </>
  );
}

/** The names in a list field: separated by commas or blanks, each kept once. */
export function mcpServerNames(text: string): string[] {
  return [...new Set(text.split(/[\s,]+/).filter((name) => name !== ""))];
}

/**
 * One line of names or paths for the repo's workers: the MCP servers they may load (none by
 * default: workers start lean) or the local files for every new worktree (#1583). Saves when the
 * field is left, on Enter (one line), when the view goes and before the app quits (#1346); the
 * core's reply shows what it stored.
 */
function ListField({
  testId,
  field,
  label,
  placeholder,
  hint,
  saved,
  onCommit,
  parse = (text) => ({ names: mcpServerNames(text) }),
  lines = false,
  note = null,
}: {
  readonly testId: string;
  /** The field's part of the test id (`worker-mcp-servers`, `worktree-files`). */
  readonly field: string;
  readonly label: string;
  readonly placeholder: string;
  readonly hint: string;
  readonly saved: readonly string[];
  readonly onCommit: (names: string[]) => void;
  /** The names in the typed text, or why it cannot be stored (kept in the field to fix). */
  readonly parse?: (text: string) => { readonly names: string[] } | { readonly error: string };
  /**
   * Paths, one per line in the monospaced face (#1621): a long list stays readable and each entry
   * is removed by deleting its line. Return starts a new line.
   */
  readonly lines?: boolean;
  /** A note on the stored names under the hint, e.g. which are missing; hidden while editing. */
  readonly note?: string | null;
}) {
  const shown = saved.join(lines ? "\n" : ", ");
  const [error, setError] = useState<string | null>(null);
  // Saves on leaving the field, on Enter (one line), when the view goes and before the app quits
  // (#1346). Not after a pause: the stored list would drop a separator or line just typed.
  const edit = useTextCommit({
    stored: shown,
    delay: null,
    multiline: lines,
    onCommit: (text) => {
      const parsed = parse(text);
      if ("error" in parsed) {
        setError(parsed.error);
        return "refused";
      }
      setError(null);
      if (parsed.names.join(", ") === saved.join(", ")) return "unchanged";
      onCommit(parsed.names);
      return "saved";
    },
  });
  const draft = edit.edited ? edit.value : null;
  const change = (text: string) => {
    edit.onChange(text);
    setError(null);
  };
  const id = `${testId}-${field}`;
  const describedBy = fieldDescribedBy(`${id}-hint`, error === null ? undefined : `${id}-error`);
  return (
    <div className="wizard-field" data-testid={`${id}-row`}>
      <label className="wizard-label" htmlFor={id}>
        {label}
      </label>
      {lines ? (
        <textarea
          id={id}
          className="input input--mono"
          rows={Math.min(Math.max((draft ?? shown).split("\n").length, 3), 8)}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          value={draft ?? shown}
          placeholder={placeholder}
          aria-invalid={error === null ? undefined : true}
          aria-describedby={describedBy}
          onChange={(e) => {
            change(e.target.value);
          }}
          onBlur={edit.onBlur}
          data-testid={id}
        />
      ) : (
        <Input
          id={id}
          type="text"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          value={draft ?? shown}
          placeholder={placeholder}
          aria-invalid={error === null ? undefined : true}
          aria-describedby={describedBy}
          onChange={(e) => {
            change(e.target.value);
          }}
          onBlur={edit.onBlur}
          onKeyDown={edit.onKeyDown}
          data-testid={id}
        />
      )}
      {error !== null && (
        <span
          className="wizard-hint wizard-hint--problem list-field__message"
          id={`${id}-error`}
          role="alert"
          data-testid={`${id}-error`}
        >
          {error}
        </span>
      )}
      <span className="wizard-hint" id={`${id}-hint`}>
        {hint}
      </span>
      {note !== null && draft === null && (
        <span
          className="wizard-hint wizard-hint--problem list-field__message"
          role="status"
          data-testid={`${id}-note`}
        >
          {note}
        </span>
      )}
    </div>
  );
}

/** The message for a typed list of files for every worker that cannot be stored (#1583). */
function worktreeFilesError(problem: WorktreeFilesProblem): string {
  const max = { max: problem.kind === "many" ? MAX_WORKTREE_FILES : MAX_WORKTREE_PATH };
  switch (problem.kind) {
    case "many":
      return t("repoDetail.worktreeFilesMany", { count: problem.count, ...max });
    case "char":
      return t("repoDetail.worktreeFilesChar", {
        path: shortPath(problem.path),
        char: problem.char,
      });
    case "long":
      return t("repoDetail.worktreeFilesLong", { path: shortPath(problem.path), ...max });
    case "space":
      return t("repoDetail.worktreeFilesSpace", { path: shortPath(problem.path) });
    case "git":
      return t("repoDetail.worktreeFilesGit", { path: shortPath(problem.path) });
    case "outside":
      return t("repoDetail.worktreeFilesOutside", { path: shortPath(problem.path) });
  }
}

/** The typed files for every worker as names to store, or the message why not. */
function parseWorktreeFiles(text: string) {
  const checked = checkWorktreeFiles(text);
  return "problem" in checked
    ? { error: worktreeFilesError(checked.problem) }
    : { names: checked.paths };
}

/** The listed files not in the working copy (#1583); `null` without a list or a working copy. */
function useMissingWorktreeFiles(account: string, repo: string, listed: readonly string[]) {
  // The answer with the list it is for, so a changed list never shows an older answer.
  const [found, setFound] = useState<{
    readonly key: string;
    readonly missing: readonly string[] | null;
  } | null>(null);
  const key = `${account}\u0000${repo}\u0000${listed.join("\n")}`;
  const empty = listed.length === 0;
  useEffect(() => {
    if (empty) return undefined;
    let live = true;
    repoWorktreeFilesMissing(account, repo).then(
      (missing) => {
        if (live) setFound({ key, missing });
      },
      () => {
        if (live) setFound({ key, missing: null });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, key, empty]);
  return empty || found?.key !== key ? null : found.missing;
}

/**
 * Local files workers most likely need and do not get yet (#2542), for the list as it is stored;
 * empty while loading, without a working copy or when the call fails.
 */
function useSuggestedWorktreeFiles(account: string, repo: string, listed: readonly string[]) {
  const [found, setFound] = useState<{
    readonly key: string;
    readonly paths: readonly string[];
  } | null>(null);
  const key = `${account}\u0000${repo}\u0000${listed.join("\n")}`;
  useEffect(() => {
    let live = true;
    repoWorktreeFilesSuggested(account, repo).then(
      (paths) => {
        if (live) setFound({ key, paths: paths ?? [] });
      },
      () => {
        if (live) setFound({ key, paths: [] });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, key]);
  return found?.key === key ? found.paths : [];
}

/**
 * The suggestion under the list of files for every worker (#2542): which ignored local files with
 * a template in the repository workers would not get, and one button that adds them.
 */
export function SuggestedWorktreeFiles({
  testId,
  paths,
  onAdd,
}: {
  readonly testId: string;
  readonly paths: readonly string[];
  readonly onAdd: () => void;
}) {
  if (paths.length === 0) return null;
  return (
    <div className="worktree-suggest" role="status" data-testid={`${testId}-worktree-suggest`}>
      <span className="wizard-hint list-field__message">
        {t("repoDetail.worktreeFilesSuggested", {
          paths: paths.map((path) => shortPath(path)).join(", "),
        })}
      </span>
      <Button variant="secondary" onClick={onAdd} data-testid={`${testId}-worktree-suggest-add`}>
        {t("repoDetail.worktreeFilesSuggestedAdd")}
      </Button>
    </div>
  );
}

/** One empty list, so an older core without checkout files does not read the survey again. */
const NO_CHECKOUT_FILES: readonly never[] = [];

export function RepoWorkersPanel({
  account,
  repo,
  testId,
  focusCheckout = false,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
  /** Scroll to the checkout files and focus them once they show (a deep link, #2636). */
  readonly focusCheckout?: boolean;
}) {
  const [loaded, setLoaded] = useRepoOptions(account, repo);
  const save = useInstantSave();
  const router = useRouter();
  const missing = useMissingWorktreeFiles(
    account,
    repo,
    loaded.state === "ready" ? (loaded.saved.worktree_files ?? []) : [],
  );
  const suggested = useSuggestedWorktreeFiles(
    account,
    repo,
    loaded.state === "ready" ? (loaded.saved.worktree_files ?? []) : [],
  );
  const checkoutSurvey = useCheckoutSurvey(
    account,
    repo,
    loaded.state === "ready"
      ? (loaded.saved.checkout_files ?? NO_CHECKOUT_FILES)
      : NO_CHECKOUT_FILES,
  );
  if (loaded.state !== "ready") return <LoadState loaded={loaded} testId={testId} />;
  const saved = loaded.saved;
  // Shown as switched at once; the stored reply replaces it, a failure keeps it for "Try again".
  const change = (patch: Partial<RepoOptions>, key: string, task: () => Promise<RepoOptions>) => {
    setLoaded((now) =>
      now.state === "ready" ? { state: "ready", saved: { ...now.saved, ...patch } } : now,
    );
    save.run(key, async () => {
      const stored = await task();
      setLoaded((now) =>
        now.state === "ready"
          ? {
              state: "ready",
              saved: {
                ...now.saved,
                triage: stored.triage ?? true,
                triage_backlog: stored.triage_backlog ?? true,
                triage_rules: stored.triage_rules ?? "",
                context_optimization: stored.context_optimization ?? true,
                worker_permissions: stored.worker_permissions,
                worker_follow_ups: stored.worker_follow_ups,
                follow_up_approval: stored.follow_up_approval ?? false,
                worker_sub_agents: stored.worker_sub_agents,
                worker_mcp_servers: stored.worker_mcp_servers ?? [],
                worktree_files: stored.worktree_files ?? [],
                checkout_files: stored.checkout_files ?? [],
              },
            }
          : now,
      );
    });
  };
  return (
    <div className="repo-options" data-testid={testId}>
      <Switch
        testId={`${testId}-triage`}
        label={t("triage.repoLabel")}
        hint={t("triage.repoHint")}
        checked={saved.triage !== false}
        disabled={false}
        onChange={(on) => {
          change({ triage: on }, "triage", () => setRepoTriage(account, repo, on));
        }}
      />
      {saved.triage !== false && (
        <Switch
          testId={`${testId}-triage-backlog`}
          label={t("triage.backlogLabel")}
          hint={t("triage.backlogHint")}
          checked={saved.triage_backlog !== false}
          disabled={false}
          onChange={(on) => {
            change({ triage_backlog: on }, "triage_backlog", () =>
              setRepoTriageBacklog(account, repo, on),
            );
          }}
        />
      )}
      {saved.triage !== false && (
        <TriageRulesField
          testId={`${testId}-triage-rules`}
          label={t("triage.repoRulesLabel")}
          hint={t("triage.repoRulesHint")}
          stored={saved.triage_rules ?? ""}
          disabled={false}
          onCommit={(rules) => {
            change({ triage_rules: rules.trim() }, "triage_rules", () =>
              setRepoTriageRules(account, repo, rules),
            );
          }}
        >
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="secondary"
              onClick={router.openTriageRules}
              data-testid={`${testId}-triage-rules-open`}
            >
              {t("triage.repoRulesOpen")}
            </Button>
          </div>
        </TriageRulesField>
      )}
      <Switch
        testId={`${testId}-context`}
        label={t("repoContext.label")}
        hint={t("repoContext.hint")}
        checked={saved.context_optimization !== false}
        disabled={false}
        onChange={(on) => {
          change({ context_optimization: on }, "context", () =>
            setRepoContextOptimization(account, repo, on),
          );
        }}
      />
      <RepoContextPanel
        account={account}
        repo={repo}
        enabled={saved.context_optimization !== false}
        testId={`${testId}-context-files`}
      />
      <Switch
        testId={`${testId}-worker-guard`}
        label={t("repoDetail.workerGuardLabel")}
        hint={t("repoDetail.workerGuardHint")}
        checked={saved.worker_permissions === "guarded"}
        disabled={false}
        onChange={(on) => {
          const permissions = on ? "guarded" : "unattended";
          change({ worker_permissions: permissions }, "guard", () =>
            setRepoWorkerPermissions(account, repo, permissions),
          );
        }}
      />
      <FollowUpSwitches
        testId={testId}
        saved={saved}
        onFollowUps={(on) => {
          change({ worker_follow_ups: on }, "follow-ups", () =>
            setRepoWorkerFollowUps(account, repo, on),
          );
        }}
        onApproval={(on) => {
          change({ follow_up_approval: on }, "follow-up-approval", () =>
            setRepoFollowUpApproval(account, repo, on),
          );
        }}
      />
      <Switch
        testId={`${testId}-worker-sub-agents`}
        label={t("repoDetail.workerSubAgentsLabel")}
        hint={t("repoDetail.workerSubAgentsHint")}
        checked={saved.worker_sub_agents}
        disabled={false}
        onChange={(on) => {
          change({ worker_sub_agents: on }, "sub-agents", () =>
            setRepoWorkerSubAgents(account, repo, on),
          );
        }}
      />
      <ListField
        testId={testId}
        field="worker-mcp-servers"
        label={t("repoDetail.workerMcpServersLabel")}
        placeholder={t("repoDetail.workerMcpServersNone")}
        hint={t("repoDetail.workerMcpServersHint")}
        saved={saved.worker_mcp_servers ?? []}
        onCommit={(names) => {
          change({ worker_mcp_servers: names }, "mcp-servers", () =>
            setRepoWorkerMcpServers(account, repo, names),
          );
        }}
      />
      <ListField
        testId={testId}
        field="worktree-files"
        label={t("repoDetail.worktreeFilesLabel")}
        placeholder={t("repoDetail.worktreeFilesNone")}
        hint={t("repoDetail.worktreeFilesHint")}
        saved={saved.worktree_files ?? []}
        parse={parseWorktreeFiles}
        lines
        note={
          missing === null || missing.length === 0
            ? null
            : t("repoDetail.worktreeFilesMissing", {
                paths: missing.map((path) => shortPath(path)).join(", "),
              })
        }
        onCommit={(paths) => {
          change({ worktree_files: paths }, "worktree-files", () =>
            setRepoWorktreeFiles(account, repo, paths),
          );
        }}
      />
      <SuggestedWorktreeFiles
        testId={testId}
        paths={suggested}
        onAdd={() => {
          const paths = [...(saved.worktree_files ?? []), ...suggested];
          change({ worktree_files: paths }, "worktree-files", () =>
            setRepoWorktreeFiles(account, repo, paths),
          );
        }}
      />
      <CheckoutFilesSection
        testId={testId}
        focus={focusCheckout}
        files={saved.checkout_files ?? NO_CHECKOUT_FILES}
        survey={checkoutSurvey}
        onChange={(files) => {
          change({ checkout_files: files }, "checkout-files", () =>
            setRepoCheckoutFiles(account, repo, files),
          );
        }}
      />
      <SaveStatus state={save.state} onRetry={save.retry} testId={testId} />
    </div>
  );
}

/**
 * Which language Gitoodo writes in on the forge for this repository (#980): its own choice or
 * the one under Settings → Language. Saves on change (#935).
 */
export function RepoForgeLanguagePanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useRepoOptions(account, repo);
  // The global choice the default option names; "app" until the settings are read.
  const [globalLanguage, setGlobalLanguage] = useState<ForgeLanguage>("app");
  const save = useInstantSave();
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setGlobalLanguage(settings.forge_language ?? "app");
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  if (loaded.state !== "ready") return <LoadState loaded={loaded} testId={testId} />;
  const own = loaded.saved.forge_language;
  const pick = (next: ForgeLanguage | null) => {
    if (next === own) return;
    setLoaded((now) =>
      now.state === "ready"
        ? { state: "ready", saved: { ...now.saved, forge_language: next } }
        : now,
    );
    save.run("forge-language", async () => {
      try {
        const stored = await setRepoForgeLanguage(account, repo, next);
        setLoaded((now) =>
          now.state === "ready"
            ? { state: "ready", saved: { ...now.saved, forge_language: stored.forge_language } }
            : now,
        );
      } catch (err: unknown) {
        // The select shows what is stored; the bar offers to send the choice again.
        setLoaded((now) =>
          now.state === "ready"
            ? { state: "ready", saved: { ...now.saved, forge_language: own } }
            : now,
        );
        throw err;
      }
    });
  };
  const selectId = `${testId}-select`;
  const label = t("settings.forgeLanguage");
  return (
    <div className="repo-options" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <label className="wizard-label" htmlFor={selectId}>
          {label}
        </label>
        <div className="repo-settings__row">
          <select
            id={selectId}
            className="input repo-settings__select"
            value={own ?? ""}
            aria-describedby={`${testId}-hint`}
            onChange={(e) => {
              pick(forgeLanguageOptions().find((o) => o.value === e.target.value)?.value ?? null);
            }}
            data-testid={selectId}
          >
            <option value="">
              {t("repoDetail.forgeLanguageDefault", {
                // "Same as the app" names the app language itself.
                language: forgeLanguageLabel(globalLanguage === "app" ? lang : globalLanguage),
              })}
            </option>
            {forgeLanguageOptions().map((option) => (
              <option key={option.value} value={option.value} lang={option.lang}>
                {option.label}
              </option>
            ))}
          </select>
          {own !== null && (
            <Button
              variant="secondary"
              onClick={() => {
                pick(null);
              }}
              aria-label={t("repoSettings.useDefaultFor", { setting: label })}
              data-testid={`${testId}-default`}
            >
              {t("repoSettings.useDefault")}
            </Button>
          )}
          <SaveStatus state={save.state} onRetry={save.retry} testId={testId} />
        </div>
        <span className="wizard-hint" id={`${testId}-hint`}>
          {t("repoDetail.forgeLanguageHint")}
        </span>
      </div>
    </div>
  );
}
