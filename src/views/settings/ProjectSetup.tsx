// New project and adopt repo (#399): pick an account and a repo, see the plan, confirm once, then
// read each step's result. The plan and every forge call live in the core (#398). Since #430 it is
// the "Add repository" step of the repo list and ends in the repo's detail view. Since #1653 a new
// project brings its local folder (cloned into, or its files pushed as the first state) and is
// turned on in Gitoodo right away; the sidebar's "New project" opens it.

import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type RefObject,
} from "react";
import {
  listRepos,
  openUrl,
  projectFolderCheck,
  projectFolderSuggest,
  repoSetupApply,
  repoSetupPlan,
  type FolderCheck,
  type NewProject,
  type SetupPlan,
  type SetupSkipReason,
  type SetupStepKind,
  type SetupStepResult,
} from "../../core/api";
import { announceRepoPoll } from "../../state/repoWork";
import type { AccountConfig, CmdError } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { useCandidates, type CandidateState } from "../../state/candidates";
import { Picker } from "../../ui/Picker";
import { ErrorBar } from "../../ui/ErrorBar";
import { useFocusRescue } from "../../ui/focusRescue";
import { fieldDescribedBy } from "../../ui/field";
import { Icon } from "../../ui/Icon";
import { Page, Switch } from "./GeneralPages";
import { FolderButton } from "./FolderButton";
import { toCmdError } from "./model";
import { useFullWidthPage } from "./fullWidth";
import {
  ciBlocked,
  folderBlocks,
  folderFills,
  fullName,
  nameProblem,
  ownerProblem,
  branchProblem,
  planErrorKey,
  planLines,
  refusalKey,
  resultLines,
  resultSummary,
  stepErrorKey,
  stepNameKey,
  type FolderState,
  type NameProblem,
  type SetupLine,
  type SetupMode,
  type SetupTone,
} from "./setupFlow";
import { SetupSuggestions } from "./SetupSuggestions";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";

const ID = "settings-project-setup";

const DETAIL: Record<SetupStepKind, MessageKey> = {
  "create-repo": "projectSetup.detailCreateRepo",
  "merge-style": "projectSetup.detailMergeStyle",
  "delete-branch-after-merge": "projectSetup.detailDeleteBranch",
  "require-gate-check": "projectSetup.detailRequireGate",
  "protect-base": "projectSetup.detailProtectBase",
  "lock-base": "projectSetup.detailLockBase",
  "protect-release": "projectSetup.detailProtectRelease",
  labels: "projectSetup.detailLabels",
  "ci-workflow": "projectSetup.detailCi",
  "test-guidance": "projectSetup.detailCi",
  "local-copy": "projectSetup.detailClone",
  activate: "projectSetup.detailActivatePaused",
  "worker-access": "projectSetup.detailWorkerAccess",
  "merge-access": "projectSetup.detailMergeAccess",
};

type FolderMode = "new" | "existing" | "none";

const SKIP: Record<SetupSkipReason, MessageKey> = {
  unsupported: "projectSetup.skipUnsupported",
  denied: "projectSetup.skipDenied",
  "no-ci": "projectSetup.skipNoCi",
  "no-template": "projectSetup.skipNoTemplate",
  "no-runner": "projectSetup.skipNoRunner",
  "no-branch": "projectSetup.skipNoBranch",
  "no-workflow": "projectSetup.skipNoWorkflow",
  "workflow-failed": "projectSetup.skipWorkflowFailed",
  unverified: "projectSetup.skipUnverified",
  "pull-open": "projectSetup.skipPullOpen",
  "workflow-pull": "projectSetup.skipWorkflowPull",
};

const STATE: Record<SetupTone, MessageKey> = {
  create: "projectSetup.stateCreate",
  change: "projectSetup.stateChange",
  after: "projectSetup.stateAfter",
  skipped: "projectSetup.stateSkipped",
  done: "projectSetup.stateDone",
  failed: "projectSetup.stateFailed",
};

/** Reuses the readiness checklist's marks: dot = will change, ring = left out, check = done. */
const LOOK: Record<SetupTone, string> = {
  create: "needs-change",
  change: "needs-change",
  after: "after",
  skipped: "unsupported",
  done: "fits",
  failed: "failed",
};

const MERGE: Readonly<Record<string, MessageKey>> = {
  squash: "settings.dispatcherMergeSquash",
  "fast-forward": "settings.dispatcherMergeFastForward",
  merge: "settings.dispatcherMergeMerge",
  rebase: "settings.dispatcherMergeRebase",
};

const PROBLEM: Record<NameProblem, MessageKey> = {
  empty: "projectSetup.nameEmpty",
  invalid: "projectSetup.nameInvalid",
  "too-long": "projectSetup.nameTooLong",
};

type Flow =
  | { readonly phase: "edit" }
  | { readonly phase: "planning" }
  | { readonly phase: "planned"; readonly plan: SetupPlan }
  | { readonly phase: "applying"; readonly plan: SetupPlan }
  | {
      readonly phase: "applied";
      readonly results: readonly SetupStepResult[];
      readonly suggestions: SetupPlan["suggestions"];
      readonly rerunning: boolean;
    }
  | { readonly phase: "failed"; readonly error: CmdError; readonly plan: SetupPlan | null };

type Repos =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly list: readonly string[] };

/** What the folder and activation steps will do, from their detail and the folder check. */
function localReason(line: SetupLine, fills: boolean): string | null {
  if (line.kind === "local-copy") {
    return t(fills ? "projectSetup.detailPush" : "projectSetup.detailClone", {
      detail: line.detail ?? "",
    });
  }
  if (line.kind === "worker-access") {
    return t(DETAIL[line.kind], { detail: line.detail ?? "" });
  }
  if (line.kind === "activate") {
    return t(
      line.detail === "active"
        ? "projectSetup.detailActivateActive"
        : "projectSetup.detailActivatePaused",
    );
  }
  return null;
}

/** The text under a line's name: the planned change, the skip reason or the failure. */
function lineReason(line: SetupLine, isPrivate: boolean, fills: boolean): string | null {
  switch (line.tone) {
    case "skipped":
      if (line.kind === "test-guidance" && line.reason === "pull-open") {
        return t("projectSetup.skipGuidancePullOpen");
      }
      return line.reason === null ? null : t(SKIP[line.reason]);
    case "failed": {
      const text = t(stepErrorKey(line.error));
      return line.message === null || line.message === "" ? text : `${text} ${line.message}`;
    }
    case "create":
      return t(DETAIL["create-repo"], {
        detail: line.detail ?? "",
        visibility: t(isPrivate ? "projectSetup.private" : "projectSetup.public"),
      });
    case "change": {
      if (line.viaPull) {
        return t("projectSetup.detailCiPull", { detail: line.detail ?? "" });
      }
      if (line.kind === "merge-style" && line.detail !== null) {
        const key = MERGE[line.detail];
        return t(DETAIL[line.kind], { detail: key === undefined ? line.detail : t(key) });
      }
      return t(DETAIL[line.kind], { detail: line.detail ?? "" });
    }
    case "after":
      return localReason(line, fills);
    case "done":
      return line.pull === null
        ? null
        : t(
            line.kind === "test-guidance"
              ? "projectSetup.resultGuidancePull"
              : "projectSetup.resultPull",
            {
              number: String(line.pull.number),
            },
          );
  }
}

/** The link under a line: the pull request it opened or found, or the forge page to do it by hand. */
function lineLink(line: SetupLine): MessageKey | null {
  if (line.url === null) return null;
  if (line.pull !== null || line.reason === "pull-open") return "projectSetup.openPull";
  return "projectSetup.openForge";
}

function Line({
  line,
  isPrivate,
  fills = false,
}: {
  readonly line: SetupLine;
  readonly isPrivate: boolean;
  readonly fills?: boolean;
}) {
  const id = `${ID}-step-${line.kind}`;
  const reason = lineReason(line, isPrivate, fills);
  const link = lineLink(line);
  const [openFailed, setOpenFailed] = useState(false);
  return (
    <li className={`readiness-item readiness-item--${LOOK[line.tone]}`} data-testid={id}>
      <span className="readiness-item__mark" aria-hidden="true">
        {line.tone === "done" && <Icon name="check" />}
        {line.tone === "failed" && "!"}
      </span>
      <div className="readiness-item__body">
        <div className="readiness-item__head">
          <span className="readiness-item__name">{t(stepNameKey(line.kind))}</span>
          <span className="readiness-item__state" data-testid={`${id}-state`}>
            {t(STATE[line.tone])}
          </span>
        </div>
        {reason !== null && (
          <p className="readiness-item__reason" data-testid={`${id}-reason`}>
            {reason}
          </p>
        )}
        {line.missingPermission !== null && (
          <p className="project-setup__permission" data-testid={`${id}-permission`}>
            {t("projectSetup.missingPermission")} <code>{line.missingPermission}</code>
          </p>
        )}
        {link !== null && line.url !== null && (
          <div className="readiness-item__actions">
            <button
              type="button"
              className="readiness-item__link"
              onClick={() => {
                const url = line.url;
                if (url === null) return;
                setOpenFailed(false);
                openUrl(url).catch(() => {
                  setOpenFailed(true);
                });
              }}
              data-testid={`${id}-open`}
            >
              {t(link)}
              <Icon name="external" />
            </button>
          </div>
        )}
        {openFailed && (
          <p className="readiness-item__reason" role="alert" data-testid={`${id}-open-error`}>
            {t("projectSetup.openFailed")}
          </p>
        )}
      </div>
    </li>
  );
}

/** One text input with its hint and, once the user tried to go on, its problem. */
function NameInput({
  field,
  label,
  hint,
  value,
  problem,
  problemText,
  disabled,
  onChange,
  candidates,
}: {
  readonly field: "owner" | "name" | "branch";
  readonly label: string;
  readonly hint: string;
  readonly value: string;
  readonly problem: NameProblem | null;
  /** Replaces the text of the problem, for a field with its own rule. */
  readonly problemText?: string;
  readonly disabled: boolean;
  readonly onChange: (value: string) => void;
  /** Offers the forge's choices instead of free text (#728). */
  readonly candidates?: CandidateState;
}) {
  const testId = `${ID}-${field}`;
  return (
    <div className="wizard-field project-setup__field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      {candidates === undefined ? (
        <Input
          id={`${testId}-input`}
          type="text"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          value={value}
          disabled={disabled}
          aria-invalid={problem !== null}
          aria-describedby={fieldDescribedBy(
            `${testId}-hint`,
            problem === null ? undefined : `${testId}-error`,
          )}
          onChange={(e) => {
            onChange(e.target.value);
          }}
          data-testid={`${testId}-input`}
        />
      ) : (
        <Picker
          id={`${testId}-input`}
          testId={`${testId}-picker`}
          look="person"
          values={value.trim() === "" ? [] : [value.trim()]}
          options={candidates.options}
          loading={candidates.loading}
          failed={candidates.failed}
          placeholder={t("picker.placeholderOwner")}
          disabled={disabled}
          invalid={problem !== null}
          describedBy={fieldDescribedBy(
            `${testId}-hint`,
            problem === null ? undefined : `${testId}-error`,
          )}
          onChange={(next) => {
            onChange(next[0] ?? "");
          }}
        />
      )}
      <span className="wizard-hint" id={`${testId}-hint`}>
        {hint}
      </span>
      {problem !== null && (
        <span
          className="dispatcher-error"
          id={`${testId}-error`}
          role="alert"
          data-testid={`${testId}-error`}
        >
          {problemText ?? t(PROBLEM[problem])}
        </span>
      )}
    </div>
  );
}

function Segments<T extends string>({
  testId,
  legend,
  value,
  options,
  disabled,
  onPick,
}: {
  readonly testId: string;
  readonly legend: string;
  readonly value: T;
  readonly options: readonly { readonly value: T; readonly label: string }[];
  readonly disabled: boolean;
  readonly onPick: (value: T) => void;
}) {
  return (
    <fieldset className="settings-segments" disabled={disabled} data-testid={testId}>
      <legend className="visually-hidden">{legend}</legend>
      {options.map((option) => (
        <label
          key={option.value}
          className="settings-segment"
          data-testid={`${testId}-${option.value}`}
        >
          <input
            className="visually-hidden"
            type="radio"
            name={testId}
            checked={option.value === value}
            onChange={() => {
              onPick(option.value);
            }}
            data-testid={`${testId}-${option.value}-input`}
          />
          <span>{option.label}</span>
        </label>
      ))}
    </fieldset>
  );
}

/** Repos the account can see, for "adopt existing repo". */
function useRepos(account: AccountConfig | undefined, active: boolean): [Repos, () => void] {
  // Each answer is tagged with the request it belongs to; anything older reads as loading.
  const [answer, setAnswer] = useState<{ readonly key: string; readonly repos: Repos } | null>(
    null,
  );
  const [attempt, setAttempt] = useState(0);
  const id = account?.id;
  const key = `${id ?? ""}#${String(attempt)}`;
  useEffect(() => {
    if (!active || id === undefined) return;
    let live = true;
    listRepos(id).then(
      (list) => {
        if (live) {
          setAnswer({
            key,
            repos: { state: "ready", list: [...list].sort((a, b) => a.localeCompare(b)) },
          });
        }
      },
      () => {
        if (live) setAnswer({ key, repos: { state: "failed" } });
      },
    );
    return () => {
      live = false;
    };
  }, [id, active, key]);
  return [
    answer?.key === key ? answer.repos : { state: "loading" },
    () => {
      setAttempt((n) => n + 1);
    },
  ];
}

/** The folder check in words: what happens with the files, and what to look at first. */
function FolderSummary({
  check,
  secretsConfirmed,
  disabled,
  onConfirmSecrets,
}: {
  readonly check: FolderCheck;
  readonly secretsConfirmed: boolean;
  readonly disabled: boolean;
  readonly onConfirmSecrets: (confirmed: boolean) => void;
}) {
  const testId = `${ID}-folder-check`;
  if (check.kind === "clone") {
    return (
      <p className="settings-switch__hint" data-testid={testId} data-kind="clone">
        {t("projectSetup.folderClone")}
      </p>
    );
  }
  if (check.kind === "refused") {
    return (
      <p className="dispatcher-error" role="alert" data-testid={testId} data-kind="refused">
        {t(refusalKey(check.reason))}
        {check.detail !== null && (
          <>
            {" "}
            <code>{check.detail}</code>
          </>
        )}
      </p>
    );
  }
  const what = check.init
    ? "projectSetup.folderPublishPlain"
    : check.commit
      ? "projectSetup.folderPublishNoCommit"
      : "projectSetup.folderPublishRepo";
  return (
    <div className="project-setup__folder-check" data-testid={testId} data-kind="publish">
      <p className="settings-switch__hint">
        {t(what, { count: check.files, branch: check.branch ?? "" })}
      </p>
      {!check.gitignore && (
        <p className="settings-switch__hint" data-testid={`${testId}-no-gitignore`}>
          {t("projectSetup.folderNoGitignore")}
        </p>
      )}
      {check.uncommitted && (
        <p className="settings-switch__hint" data-testid={`${testId}-uncommitted`}>
          {t("projectSetup.folderUncommitted")}
        </p>
      )}
      {check.large.length > 0 && (
        <p className="settings-switch__hint" data-testid={`${testId}-large`}>
          {t("projectSetup.folderLarge")} <code>{check.large.join(", ")}</code>
        </p>
      )}
      {check.secrets.length > 0 && (
        <div className="project-setup__secrets" data-testid={`${testId}-secrets`}>
          <p className="dispatcher-error" role="alert">
            {t("projectSetup.folderSecrets")} <code>{check.secrets.join(", ")}</code>
          </p>
          <label className="project-setup__confirm">
            <input
              type="checkbox"
              checked={secretsConfirmed}
              disabled={disabled}
              onChange={(e) => {
                onConfirmSecrets(e.target.checked);
              }}
              data-testid={`${testId}-secrets-confirm`}
            />
            <span>{t("projectSetup.folderSecretsConfirm")}</span>
          </label>
        </div>
      )}
    </div>
  );
}

export function ProjectSetupPage({
  initialMode = "new",
  initialAccount = null,
  initialRepo = "",
  backLabel,
  onOpen,
  onBack,
}: {
  readonly initialMode?: SetupMode;
  readonly initialAccount?: string | null;
  /** The repo to adopt, preselected when the detail view asks to adopt the recommendation. */
  readonly initialRepo?: string;
  readonly backLabel: string;
  /** Continues in the repo's detail view once the repo exists. */
  readonly onOpen: (account: string, repo: string) => void;
  readonly onBack: () => void;
}) {
  useFullWidthPage();
  const { accounts } = useSync();
  const [mode, setMode] = useState<SetupMode>(initialMode);
  const [accountId, setAccountId] = useState<string | null>(initialAccount);
  const account = accounts.find((a) => a.id === accountId) ?? accounts[0];
  const [owner, setOwner] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [isPrivate, setIsPrivate] = useState(true);
  // The branch the new repository starts with: the default branch, which Gitoodo never changes.
  const [branch, setBranch] = useState("main");
  const [picked, setPicked] = useState(initialRepo);
  // On by default, as recommended: the gate check is required only together with its workflow.
  const [ci, setCi] = useState(true);
  const [checked, setChecked] = useState(false);
  const [folderMode, setFolderMode] = useState<FolderMode>("new");
  // `null` follows the suggestion for "new folder"; a typed or picked path replaces it.
  const [folderPath, setFolderPath] = useState<string | null>(null);
  const [suggestion, setSuggestion] = useState<{ readonly repo: string; readonly path: string }>({
    repo: "",
    path: "",
  });
  const [folder, setFolder] = useState<FolderState>({ state: "none" });
  const [secretsConfirmed, setSecretsConfirmed] = useState(false);
  const [activate, setActivate] = useState(true);
  const [autopilot, setAutopilot] = useState(false);
  const [flow, setFlow] = useState<Flow>({ phase: "edit" });
  const [repos, loadRepos] = useRepos(account, mode === "adopt");
  const ownerScope = useMemo(
    () => (account === undefined ? [] : [{ account: account.id, repo: null }]),
    [account],
  );
  const owners = useCandidates(ownerScope, "owners");
  // The retry button leaves while the list loads; focus then goes to the repo choice, or back to
  // the retry button if loading failed again (#337).
  const armRepos = useFocusRescue(repos.state, () =>
    document.querySelector<HTMLElement>(
      `#${ID}-repo-input, [data-testid="${ID}-repos-error-action"]`,
    ),
  );
  const reloadRepos = () => {
    armRepos();
    loadRepos();
  };
  const generation = useRef(0);
  const planTitle = useRef<HTMLHeadingElement>(null);
  const planButton = useRef<HTMLButtonElement>(null);
  const focusPlanButton = useRef(false);
  const resultTitle = useRef<HTMLHeadingElement>(null);
  const accountField = useId();

  useEffect(() => {
    const gen = generation;
    return () => {
      gen.current++;
    };
  }, []);

  // The suggested folder follows owner and name (`<clone folder>/<owner>/<name>`).
  const suggestFor =
    mode === "new" && account !== undefined && nameProblem(name.trim()) === null
      ? fullName(owner ?? account.login, name)
      : "";
  useEffect(() => {
    if (suggestFor === "") return;
    let live = true;
    projectFolderSuggest(suggestFor).then(
      (path) => {
        if (live) setSuggestion({ repo: suggestFor, path });
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [suggestFor]);

  useEffect(() => {
    if (flow.phase === "planned") planTitle.current?.focus();
    // Cancelling the plan removes the focused button: hand the focus to "Show plan".
    if (flow.phase === "edit" && focusPlanButton.current) {
      focusPlanButton.current = false;
      planButton.current?.focus();
    }
    if (flow.phase === "applied" && !flow.rerunning) resultTitle.current?.focus();
  }, [flow]);

  if (account === undefined) {
    return (
      <Page
        page="projectSetup"
        title={t("repoDetail.addTitle")}
        hint={t("repoDetail.addHint")}
        backLabel={backLabel}
        onBack={onBack}
      >
        <EmptyState role="status" data-testid={`${ID}-no-accounts`}>
          {t("projectSetup.noAccounts")}
        </EmptyState>
      </Page>
    );
  }

  const ownerText = owner ?? account.login;
  const repo = mode === "new" ? fullName(ownerText, name) : picked;
  const suggested = suggestion.repo === repo ? suggestion.path : "";
  const path = folderMode === "none" ? "" : (folderPath ?? (folderMode === "new" ? suggested : ""));
  const create: NewProject | null =
    mode === "new"
      ? {
          private: isPrivate,
          branch: branch.trim() === "" ? null : branch.trim(),
          folder: path.trim() === "" ? null : path.trim(),
          allow_secrets: secretsConfirmed,
          activate: activate ? (autopilot ? "active" : "paused") : null,
        }
      : null;
  const fills = folderFills(folder);
  const folderMissing = mode === "new" && checked && folderMode !== "none" && path.trim() === "";
  const busy = flow.phase === "planning" || flow.phase === "applying";
  const ownerIssue = mode === "new" && checked ? ownerProblem(ownerText) : null;
  const nameIssue = mode === "new" && checked ? nameProblem(name.trim()) : null;
  // Not a settings page entry: the new-project form is no page the settings search lists.
  const branchLabel = t("projectSetup.branch");
  const branchIssue = mode === "new" && checked ? branchProblem(branch) : null;
  const plan = flow.phase === "planned" || flow.phase === "applying" ? flow.plan : null;
  const ciReason = ciBlocked(plan);

  // Every change to the input drops the plan and results: they belong to the old input.
  const edit =
    <A extends unknown[]>(apply: (...args: A) => void) =>
    (...args: A) => {
      generation.current++;
      apply(...args);
      setFlow({ phase: "edit" });
    };

  const plan_ = (ticket: number) => {
    repoSetupPlan(account.id, repo, create, ci).then(
      (next) => {
        if (ticket === generation.current) setFlow({ phase: "planned", plan: next });
      },
      (err: unknown) => {
        if (ticket === generation.current) fail(err, null);
      },
    );
  };

  const fail = (err: unknown, previous: SetupPlan | null) => {
    setFlow({ phase: "failed", error: toCmdError(err), plan: previous });
  };

  const showPlan = () => {
    if (mode === "new") {
      setChecked(true);
      if (
        ownerProblem(ownerText) !== null ||
        nameProblem(name.trim()) !== null ||
        branchProblem(branch) !== null
      ) {
        return;
      }
      if (folderMode !== "none" && path.trim() === "") return;
    } else if (picked === "") {
      setChecked(true);
      return;
    }
    const ticket = ++generation.current;
    setFlow({ phase: "planning" });
    const chosen = create?.folder ?? null;
    if (mode !== "new" || folderMode === "none") {
      setFolder({ state: "none" });
      plan_(ticket);
      return;
    }
    if (chosen === null) {
      setFlow({ phase: "edit" });
      return;
    }
    // The folder is checked first: a refused one stops before the forge is asked.
    setFolder({ state: "checking" });
    projectFolderCheck(account.id, repo, chosen).then(
      (check) => {
        if (ticket !== generation.current) return;
        setFolder({ state: "checked", check });
        if (check.kind === "refused") setFlow({ phase: "edit" });
        else plan_(ticket);
      },
      (err: unknown) => {
        if (ticket !== generation.current) return;
        setFolder({ state: "failed" });
        fail(err, null);
      },
    );
  };

  const run = (previous: SetupPlan | null, results: readonly SetupStepResult[] | null) => {
    const ticket = ++generation.current;
    if (results === null && previous !== null) setFlow({ phase: "applying", plan: previous });
    if (results !== null) {
      setFlow({ phase: "applied", results, suggestions: previous?.suggestions, rerunning: true });
    }
    repoSetupApply(account.id, repo, create, ci).then(
      (next) => {
        if (ticket === generation.current) {
          setFlow({
            phase: "applied",
            results: next,
            suggestions: previous?.suggestions,
            rerunning: false,
          });
          if (
            previous?.repo_exists !== true &&
            !next.some((result) => result.kind === "create-repo" && !result.done)
          ) {
            void repoSetupPlan(account.id, repo, create, ci).then(
              (plan) => {
                if (ticket === generation.current) {
                  setFlow({
                    phase: "applied",
                    results: next,
                    suggestions: plan.suggestions,
                    rerunning: false,
                  });
                }
              },
              () => undefined,
            );
          }
        }
        // A repo switched on shows in the sidebar at once (its stored state, #1653).
        if (next.some((r) => r.kind === "activate" && r.done)) announceRepoPoll();
      },
      (err: unknown) => {
        if (ticket === generation.current) fail(err, previous);
      },
    );
  };

  const errorText = (error: CmdError): string => {
    const text = t(planErrorKey(error.kind, mode, error.reason, error.message));
    return error.missing_scope === undefined
      ? text
      : `${text}. ${t("projectSetup.missingPermission")} ${error.missing_scope}`;
  };

  const repoMissing = mode === "adopt" && checked && picked === "";

  return (
    <Page
      page="projectSetup"
      title={t("repoDetail.addTitle")}
      hint={t("repoDetail.addHint")}
      backLabel={backLabel}
      onBack={onBack}
    >
      <Segments
        testId={`${ID}-mode`}
        legend={t("projectSetup.mode")}
        value={mode}
        options={[
          { value: "new", label: t("projectSetup.modeNew") },
          { value: "adopt", label: t("projectSetup.modeAdopt") },
        ]}
        disabled={busy}
        onPick={edit((next: SetupMode) => {
          setMode(next);
          setChecked(false);
        })}
      />
      <section
        className="settings-section"
        aria-labelledby={`${ID}-input-title`}
        data-testid={`${ID}-input`}
      >
        <h3 className="visually-hidden" id={`${ID}-input-title`}>
          {t(mode === "new" ? "projectSetup.modeNew" : "projectSetup.modeAdopt")}
        </h3>
        <Card as="ul">
          {accounts.length > 1 && (
            <li className="settings-labels wizard-field" data-testid={`${ID}-account`}>
              <label className="wizard-label" htmlFor={accountField}>
                {t("projectSetup.account")}
              </label>
              <select
                id={accountField}
                className="input"
                value={account.id}
                disabled={busy}
                onChange={edit((e: ChangeEvent<HTMLSelectElement>) => {
                  setAccountId(e.target.value);
                  setOwner(null);
                  setPicked("");
                })}
                data-testid={`${ID}-account-input`}
              >
                {accounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {`${a.label} (${a.login})`}
                  </option>
                ))}
              </select>
            </li>
          )}
          {mode === "new" ? (
            <>
              <li className="settings-labels project-setup__names">
                <NameInput
                  field="owner"
                  label={t("projectSetup.owner")}
                  hint={t("projectSetup.ownerHint")}
                  value={ownerText}
                  problem={ownerIssue}
                  disabled={busy}
                  candidates={owners}
                  onChange={edit((value: string) => {
                    setOwner(value);
                  })}
                />
                <span className="project-setup__slash" aria-hidden="true">
                  /
                </span>
                <NameInput
                  field="name"
                  label={t("projectSetup.name")}
                  hint={t("projectSetup.nameHint")}
                  value={name}
                  problem={nameIssue}
                  disabled={busy}
                  onChange={edit((value: string) => {
                    setName(value);
                  })}
                />
              </li>
              <li className="settings-labels project-setup__names">
                <NameInput
                  field="branch"
                  label={branchLabel}
                  hint={t("projectSetup.branchHint")}
                  value={branch}
                  problem={branchIssue}
                  problemText={t("projectSetup.branchInvalid")}
                  disabled={busy}
                  onChange={edit((value: string) => {
                    setBranch(value);
                  })}
                />
              </li>
              <li className="settings-labels wizard-field" data-testid={`${ID}-visibility`}>
                <span className="wizard-label" aria-hidden="true">
                  {t("projectSetup.visibility")}
                </span>
                <Segments
                  testId={`${ID}-visibility-options`}
                  legend={t("projectSetup.visibility")}
                  value={isPrivate ? "private" : "public"}
                  options={[
                    { value: "private", label: t("projectSetup.private") },
                    { value: "public", label: t("projectSetup.public") },
                  ]}
                  disabled={busy}
                  onPick={edit((next: "private" | "public") => {
                    setIsPrivate(next === "private");
                  })}
                />
              </li>
              <li className="settings-labels wizard-field" data-testid={`${ID}-folder`}>
                <span className="wizard-label" aria-hidden="true">
                  {t("projectSetup.folder")}
                </span>
                <Segments
                  testId={`${ID}-folder-mode`}
                  legend={t("projectSetup.folder")}
                  value={folderMode}
                  options={[
                    { value: "new", label: t("projectSetup.folderNew") },
                    { value: "existing", label: t("projectSetup.folderExisting") },
                    { value: "none", label: t("projectSetup.folderNone") },
                  ]}
                  disabled={busy}
                  onPick={edit((next: FolderMode) => {
                    setFolderMode(next);
                    setFolderPath(null);
                    setFolder({ state: "none" });
                    setSecretsConfirmed(false);
                  })}
                />
                {folderMode !== "none" && (
                  <div className="project-setup__folder-row">
                    <Input
                      id={`${ID}-folder-input`}
                      type="text"
                      autoComplete="off"
                      autoCapitalize="off"
                      spellCheck={false}
                      aria-label={t("projectSetup.folderPath")}
                      placeholder={t(
                        folderMode === "new"
                          ? "projectSetup.folderNewPlaceholder"
                          : "projectSetup.folderExistingPlaceholder",
                      )}
                      value={path}
                      disabled={busy}
                      aria-invalid={folderMissing}
                      aria-describedby={`${ID}-folder-hint`}
                      onChange={edit((e: ChangeEvent<HTMLInputElement>) => {
                        setFolderPath(e.target.value);
                        setFolder({ state: "none" });
                        setSecretsConfirmed(false);
                      })}
                      data-testid={`${ID}-folder-input`}
                    />
                    <FolderButton
                      testId={`${ID}-folder-pick`}
                      start={path === "" ? suggested : path}
                      disabled={busy}
                      onPick={edit((picked: string) => {
                        setFolderPath(picked);
                        setFolder({ state: "none" });
                        setSecretsConfirmed(false);
                      })}
                    />
                  </div>
                )}
                <span className="wizard-hint" id={`${ID}-folder-hint`}>
                  {t(
                    folderMode === "new"
                      ? "projectSetup.folderNewHint"
                      : folderMode === "existing"
                        ? "projectSetup.folderExistingHint"
                        : "projectSetup.folderNoneHint",
                  )}
                </span>
                {folderMissing && (
                  <span
                    className="dispatcher-error"
                    role="alert"
                    data-testid={`${ID}-folder-error`}
                  >
                    {t("projectSetup.folderMissing")}
                  </span>
                )}
                {folder.state === "checked" && folder.check.kind === "refused" && (
                  <FolderSummary
                    check={folder.check}
                    secretsConfirmed={false}
                    disabled={busy}
                    onConfirmSecrets={() => undefined}
                  />
                )}
              </li>
              <li>
                <Switch
                  testId={`${ID}-activate`}
                  label={t("projectSetup.activate")}
                  hint={t("projectSetup.activateHint")}
                  checked={activate}
                  disabled={busy}
                  onChange={edit((next: boolean) => {
                    setActivate(next);
                    if (!next) setAutopilot(false);
                  })}
                />
              </li>
              {activate && (
                <li>
                  <Switch
                    testId={`${ID}-autopilot`}
                    label={t("projectSetup.autopilot")}
                    hint={t("projectSetup.autopilotHint")}
                    checked={autopilot}
                    disabled={busy}
                    onChange={edit((next: boolean) => {
                      setAutopilot(next);
                    })}
                  />
                </li>
              )}
            </>
          ) : (
            <li className="settings-labels wizard-field" data-testid={`${ID}-repo`}>
              <label className="wizard-label" htmlFor={`${ID}-repo-input`}>
                {t("projectSetup.repo")}
              </label>
              {repos.state === "ready" && repos.list.length > 0 && (
                <select
                  id={`${ID}-repo-input`}
                  className="input"
                  value={picked}
                  disabled={busy}
                  aria-invalid={repoMissing}
                  aria-describedby={`${ID}-repo-hint`}
                  onChange={edit((e: ChangeEvent<HTMLSelectElement>) => {
                    setPicked(e.target.value);
                  })}
                  data-testid={`${ID}-repo-input`}
                >
                  <option value="" disabled>
                    {t("projectSetup.repoChoose")}
                  </option>
                  {repos.list.map((r) => (
                    <option key={r} value={r}>
                      {r}
                    </option>
                  ))}
                </select>
              )}
              {repos.state === "loading" && (
                <span
                  className="settings-switch__hint"
                  role="status"
                  data-testid={`${ID}-repos-loading`}
                >
                  {t("projectSetup.reposLoading")}
                </span>
              )}
              {repos.state === "ready" && repos.list.length === 0 && (
                <span className="settings-switch__hint" data-testid={`${ID}-repos-none`}>
                  {t("projectSetup.reposNone")}
                </span>
              )}
              {repos.state === "failed" && (
                <ErrorBar
                  message={t("projectSetup.reposFailed")}
                  actionLabel={t("projectSetup.retry")}
                  onAction={reloadRepos}
                  testId={`${ID}-repos-error`}
                />
              )}
              <span className="wizard-hint" id={`${ID}-repo-hint`}>
                {t("projectSetup.repoHint")}
              </span>
              {repoMissing && (
                <span className="dispatcher-error" role="alert" data-testid={`${ID}-repo-error`}>
                  {t("projectSetup.repoMissing")}
                </span>
              )}
            </li>
          )}
          <li>
            <Switch
              testId={`${ID}-ci`}
              label={t("projectSetup.ci")}
              hint={
                ci && ciReason !== null
                  ? `${t("projectSetup.ciUnavailable")} ${t(SKIP[ciReason])}`
                  : t("projectSetup.ciHint")
              }
              checked={ci}
              disabled={busy}
              onChange={edit((next: boolean) => {
                setCi(next);
              })}
            />
          </li>
        </Card>
      </section>
      {(flow.phase === "edit" || flow.phase === "planning" || flow.phase === "failed") && (
        <div className="wizard-actions project-setup__actions">
          <Button
            variant="primary"
            ref={planButton}
            onClick={showPlan}
            busy={busy}
            aria-busy={flow.phase === "planning"}
            data-testid={`${ID}-plan`}
          >
            {flow.phase === "planning" ? t("projectSetup.planning") : t("projectSetup.showPlan")}
          </Button>
        </div>
      )}
      {flow.phase === "failed" && (
        <ErrorBar
          message={errorText(flow.error)}
          actionLabel={t("projectSetup.retry")}
          onAction={
            flow.plan === null
              ? showPlan
              : () => {
                  run(flow.plan, null);
                }
          }
          testId={`${ID}-error`}
        />
      )}
      {plan !== null && (
        <section
          className="readiness project-setup__panel"
          aria-labelledby={`${ID}-plan-title`}
          aria-busy={flow.phase === "applying"}
          data-testid={`${ID}-plan-panel`}
        >
          <div className="readiness__header">
            <div className="readiness__heading">
              <h3
                ref={planTitle}
                tabIndex={-1}
                className="readiness__title"
                id={`${ID}-plan-title`}
                data-testid={`${ID}-plan-title`}
              >
                {t("projectSetup.planTitle", { repo })}
              </h3>
            </div>
          </div>
          <p className="settings-switch__hint" data-testid={`${ID}-plan-intro`}>
            {mode === "new" && plan.repo_exists
              ? t("projectSetup.exists", { repo })
              : t(
                  !plan.repo_exists
                    ? "projectSetup.planNew"
                    : plan.steps.length === 0
                      ? "projectSetup.planNothing"
                      : "projectSetup.planAdopt",
                )}
          </p>
          <ul className="readiness__list" data-testid={`${ID}-plan-list`}>
            {planLines(plan, ci, fills).map((line) => (
              <Line
                key={`${line.tone}-${line.kind}`}
                line={line}
                isPrivate={isPrivate}
                fills={fills}
              />
            ))}
          </ul>
          <SetupSuggestions suggestions={plan.suggestions} />
          {folder.state === "checked" && (
            <FolderSummary
              check={folder.check}
              secretsConfirmed={secretsConfirmed}
              disabled={busy}
              onConfirmSecrets={(next) => {
                setSecretsConfirmed(next);
              }}
            />
          )}
          {plan.steps.length > 0 ? (
            <div className="readiness-confirm" data-testid={`${ID}-confirm`}>
              <p className="readiness-confirm__title">{t("projectSetup.confirmTitle")}</p>
              <p className="settings-switch__hint">{t("projectSetup.confirmText")}</p>
              <div className="account-confirm__actions">
                <Button
                  variant="primary"
                  onClick={() => {
                    run(plan, null);
                  }}
                  disabled={busy || folderBlocks(folder, secretsConfirmed)}
                  aria-busy={flow.phase === "applying"}
                  data-testid={`${ID}-apply`}
                >
                  {flow.phase === "applying" ? t("projectSetup.applying") : t("projectSetup.apply")}
                </Button>
                <Button
                  variant="secondary"
                  onClick={() => {
                    focusPlanButton.current = true;
                    edit(() => undefined)();
                  }}
                  disabled={busy}
                  data-testid={`${ID}-cancel`}
                >
                  {t("projectSetup.cancel")}
                </Button>
              </div>
            </div>
          ) : (
            plan.repo_exists && (
              <OpenRepo
                onOpen={() => {
                  onOpen(account.id, repo);
                }}
              />
            )
          )}
          {flow.phase === "applying" && (
            <p className="visually-hidden" role="status">
              {t("projectSetup.applying")}
            </p>
          )}
        </section>
      )}
      {flow.phase === "applied" && (
        <Results
          results={flow.results}
          suggestions={flow.suggestions}
          rerunning={flow.rerunning}
          repo={repo}
          titleRef={resultTitle}
          onRerun={() => {
            run(null, flow.results);
          }}
          onOpen={() => {
            onOpen(account.id, repo);
          }}
        />
      )}
    </Page>
  );
}

/** Continues in the repo's detail view, where its checklist, local copy and activation live. */
function OpenRepo({ onOpen }: { readonly onOpen: () => void }) {
  return (
    <div className="account-confirm__actions">
      <Button variant="primary" onClick={onOpen} data-testid={`${ID}-open`}>
        {t("repoDetail.openRepo")}
        <Icon name="chevron" />
      </Button>
    </div>
  );
}

function Results({
  results,
  suggestions,
  rerunning,
  repo,
  titleRef,
  onRerun,
  onOpen,
}: {
  readonly results: readonly SetupStepResult[];
  readonly suggestions: SetupPlan["suggestions"];
  readonly rerunning: boolean;
  readonly repo: string;
  readonly titleRef: RefObject<HTMLHeadingElement | null>;
  readonly onRerun: () => void;
  readonly onOpen: () => void;
}) {
  const summary = resultSummary(results);
  const failed = summary.done < summary.total;
  return (
    <section
      className="readiness project-setup__panel"
      aria-labelledby={`${ID}-result-title`}
      aria-busy={rerunning}
      data-testid={`${ID}-result`}
    >
      <div className="readiness__header">
        <div className="readiness__heading">
          <h3
            ref={titleRef}
            tabIndex={-1}
            className="readiness__title"
            id={`${ID}-result-title`}
            data-testid={`${ID}-result-title`}
          >
            {t("projectSetup.resultTitle", { repo })}
          </h3>
          {summary.total > 0 && (
            <span className="section-header__meta" data-testid={`${ID}-result-summary`}>
              {t("projectSetup.resultSummary", { done: summary.done, total: summary.total })}
            </span>
          )}
        </div>
      </div>
      <p className="settings-switch__hint" role="status" data-testid={`${ID}-result-intro`}>
        {t(
          rerunning
            ? "projectSetup.applying"
            : summary.total === 0
              ? "projectSetup.planNothing"
              : failed
                ? "projectSetup.resultFailed"
                : "projectSetup.resultDone",
        )}
      </p>
      {results.length > 0 && (
        <ul className="readiness__list" data-testid={`${ID}-result-list`}>
          {resultLines(results).map((line) => (
            <Line key={line.kind} line={line} isPrivate={false} />
          ))}
        </ul>
      )}
      <SetupSuggestions suggestions={suggestions} />
      <div className="account-confirm__actions">
        {failed && (
          <Button
            variant="primary"
            className="readiness__recheck"
            onClick={onRerun}
            busy={rerunning}
            aria-busy={rerunning}
            aria-describedby={`${ID}-rerun-hint`}
            data-testid={`${ID}-rerun`}
          >
            <Icon name="sync" />
            {t("projectSetup.rerun")}
          </Button>
        )}
        <Button
          variant={failed ? "secondary" : "primary"}
          onClick={onOpen}
          busy={rerunning}
          data-testid={`${ID}-open`}
        >
          {t("repoDetail.openRepo")}
          <Icon name="chevron" />
        </Button>
      </div>
      {failed && (
        <p className="settings-switch__hint" id={`${ID}-rerun-hint`}>
          {t("projectSetup.rerunHint")}
        </p>
      )}
    </section>
  );
}
