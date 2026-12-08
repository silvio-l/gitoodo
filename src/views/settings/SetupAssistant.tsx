// Guided orchestrator setup (#276, #569): seven steps, each derived from a check the backend runs just
// now, each with one action that does the step and a clear way out when it fails. Re-opening the
// page resumes at the first open step; every action is also possible by hand
// (docs/orchestrator/setup.md).

import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import {
  accountsNeedingToken,
  activationPreview,
  type ActivationPreview,
  dispatcherStatus,
  installSkillPackage,
  listRepos,
  repoStates,
  saveSettings,
  setRepoState,
  setupAgentsMdStatus,
  setupCreateLabels,
  setupInstallService,
  setupServiceAction,
  setupMapLabels,
  migrateLabels,
  openLoginItems,
  setupStartDispatcher,
  setupStatus,
  setupWriteAgentsMd,
  skillCatalog,
  type AgentsMdState,
  type ServiceAction,
  type ServiceName,
  type SetupStatus,
  adoptRepo,
  detachWindow,
  getWindowMode,
  type Backlog,
  type CopyRepo,
} from "../../core/api";
import type { AccountConfig, CmdError, DispatcherStatusReply, Settings } from "../../core/types";
import { stepAgent } from "../../core/aiModels";
import { t, tp, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Page, type PageProps } from "./GeneralPages";
import { BacklogChoice } from "./BacklogChoice";
import { HouseRulesPanel } from "./HouseRules";
import { ApprovalPolicyPanel } from "./ApprovalPolicy";
import { useFullWidthPage } from "./fullWidth";
import { BACKLOG_DEFAULT } from "./backlogModel";
import { BulkAdopt } from "./BulkAdopt";
import type { BulkState } from "./bulkSelection";
import { LABEL_EXISTS, summarize } from "./labelSummary";
import { planRepoState, writes } from "./repoState";
import { LocalCopies } from "./LocalCopies";
import { copyRows, pendingCopies } from "./copyPlan";
import type { SetupMode } from "./setupFlow";
import { TokenAccessList } from "./TokenAccess";
import { AgentCheckPanel, useAgentCheck } from "./AgentCheckPanel";
import { tokenAccessRows } from "./tokenAccessState";
import { controlsFor, serviceState, type ServiceControl, type ServiceState } from "./serviceState";
import {
  SETUP_STEPS,
  neighbours,
  blockedAfter,
  shownStep,
  currentStep,
  deriveSteps,
  freeLabels,
  isActive,
  pickTarget,
  planLabels,
  readiness,
  labelWork,
  legacyRenames,
  workerSeesSkill,
  workerSkillTarget,
  type Readiness,
  type ReadinessItem,
  type LabelPlan,
  type SetupStep,
  type SetupTarget,
  type StepState,
} from "./setup";
import { Button } from "../../ui/Button";
import { DesktopOffer } from "./DesktopControl";
import { onTokenReplaced } from "../../state/replaceToken";
import { prepareActivated } from "../../state/repoWork";
import { RightsCheckPanel, type RightsState } from "./RightsPanel";
import { EmptyState } from "../../ui/EmptyState";

/** How often the worker step looks at the dispatcher while it waits for the first worker. */
const POLL_MS = 5000;

const TITLE: Record<SetupStep, MessageKey> = {
  service: "setup.stepService",
  account: "setup.stepAccount",
  labels: "setup.stepLabels",
  repo: "setup.stepRepo",
  local: "setup.stepLocal",
  agent: "setup.stepAgent",
  worker: "setup.stepWorker",
};

const STATE: Record<StepState, MessageKey> = {
  done: "setup.stateDone",
  todo: "setup.stateTodo",
  blocked: "setup.stateBlocked",
  waiting: "setup.stateWaiting",
};

interface Checks {
  readonly status: SetupStatus;
  readonly dispatcher: DispatcherStatusReply | null;
  readonly needingToken: readonly string[];
}

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly checks: Checks };

type Fetched<T> = T | "failed";

const keyOf = (target: SetupTarget) => `${target.account}\n${target.repo}`;

function isCmdError(err: unknown): err is CmdError {
  return typeof err === "object" && err !== null && "kind" in err;
}

/** The failure text of a step; a missing CLI has its own fix whatever the step. */
function failure(err: unknown, fallback: MessageKey): string {
  if (!isCmdError(err)) return t(fallback);
  if (err.reason === "cli_missing") return t("setup.cliMissing");
  // Registered but silent: the person can only restart it; the cause is in the service log.
  if (err.reason === "no_answer") return t("setup.serviceNoAnswer");
  return t(fallback);
}

export function SetupAssistant({
  settings,
  onSaved,
  onBack,
  onAddAccount,
  onRenew,
  onRepos,
  initialTarget = null,
  onProject,
}: PageProps & {
  /** Opens the token wizard; it returns here when it closes. */
  readonly onAddAccount: () => void;
  readonly onRenew: (account: AccountConfig) => void;
  /** Opens the repo list, where each repo's local copy and settings live (#430). */
  readonly onRepos: () => void;
  /** Repo a project flow opened from here ended on (#569). */
  readonly initialTarget?: SetupTarget | null;
  /** Opens the new-project or adopt-repo flow; it returns here with the repo it ended on. */
  readonly onProject: (mode: SetupMode) => void;
}) {
  useFullWidthPage();
  const { accounts } = useSync();
  // The assistant needs its own window that stays open while the user copies a token or
  // looks something up elsewhere (#589); the tray popover would close on the first click outside.
  useEffect(() => {
    getWindowMode().then(
      (mode) => (mode === "popover" ? detachWindow() : undefined),
      () => undefined,
    );
  }, []);
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [chosen, setChosen] = useState<SetupTarget | null>(initialTarget);
  const [pickAccount, setPickAccount] = useState<string | null>(initialTarget?.account ?? null);
  const [agents, setAgents] = useState<{
    readonly key: string;
    readonly value: AgentsMdState | null;
  } | null>(null);
  const [skill, setSkill] = useState<boolean | null>(null);
  // The skill has to be where the worker agent looks for it (#603).
  const skillTarget = workerSkillTarget(stepAgent(settings.ai, "orchestrator"));
  const [repos, setRepos] = useState<Readonly<Record<string, Fetched<readonly string[]>>>>({});
  const [preview, setPreview] = useState<{
    readonly key: string;
    readonly value: Fetched<ActivationPreview>;
  } | null>(null);
  const [previewRound, setPreviewRound] = useState(0);
  const [choices, setChoices] = useState<Readonly<Record<string, string>>>({});
  /** The backlog choice of the adoption preview while it is open (#598). */
  const [adopt, setAdopt] = useState<Backlog>(BACKLOG_DEFAULT);
  const [adoptReady, setAdoptReady] = useState(false);
  const [busy, setBusy] = useState<SetupStep | "mode" | null>(null);
  const [errors, setErrors] = useState<Partial<Record<SetupStep | "mode", string>>>({});
  const [notes, setNotes] = useState<readonly string[]>([]);
  /** The step the user went to with Back, Next or the progress bar; `null` follows the
   * current step (#589). */
  const [viewed, setViewed] = useState<SetupStep | null>(null);
  /** Repos the bulk adoption turned on in this run (#590); the local-copy step lists them. */
  const [adopted, setAdopted] = useState<readonly CopyRepo[]>([]);
  /** Repos the user unticked in the local-copy step, and whether they confirmed it. */
  const [copySkips, setCopySkips] = useState<ReadonlySet<string>>(() => new Set());
  const [copiesConfirmed, setCopiesConfirmed] = useState(false);

  // State changes only in the callbacks, so the effects below never set state synchronously.
  const refresh = useCallback(() => {
    Promise.all([
      setupStatus(),
      dispatcherStatus().catch(() => null),
      accountsNeedingToken().catch(() => [] as string[]),
    ]).then(
      ([status, dispatcher, needingToken]) => {
        setLoaded({ state: "ready", checks: { status, dispatcher, needingToken } });
      },
      () => {
        setLoaded({ state: "failed" });
      },
    );
  }, []);

  useEffect(refresh, [refresh]);
  // A replaced token may end "token missing" in the account step.
  useEffect(() => onTokenReplaced(refresh), [refresh]);
  // The worker agent precheck (#714): no "ready" while the agent the workers run is missing.
  const { check: workerAgent, recheck: recheckAgent } = useAgentCheck();

  // A started service needs a moment to open its socket, so a check right after start or restart
  // still reads "stopped" (#529); a few follow-up checks let the shown state settle.
  const settleTimers = useRef<number[]>([]);
  const settle = useCallback(() => {
    for (const id of settleTimers.current) window.clearTimeout(id);
    settleTimers.current = SETTLE_DELAYS_MS.map((ms) => window.setTimeout(refresh, ms));
  }, [refresh]);
  useEffect(
    () => () => {
      for (const id of settleTimers.current) window.clearTimeout(id);
    },
    [],
  );

  const accountIds = accounts.map((a) => a.id);
  const checks = loaded.state === "ready" ? loaded.checks : null;
  const target =
    checks === null ? null : pickTarget(checks.status, settings.disabled_repos, accountIds, chosen);
  const targetKey = target === null ? null : keyOf(target);
  const targetActive =
    checks !== null &&
    target !== null &&
    isActive({ status: checks.status, disabled: settings.disabled_repos }, target);
  // Orchestrator rights of the target (#567): one check, in the account step once the repo is
  // active, otherwise in the repo step, where missing rights hold the activation back.
  const targetConfig = target === null ? undefined : accounts.find((a) => a.id === target.account);
  const [rights, setRights] = useState<{
    readonly key: string;
    readonly state: RightsState;
  } | null>(null);
  const rightsState = rights !== null && rights.key === targetKey ? rights.state : "loading";
  const onRightsState = (state: RightsState) => {
    if (targetKey !== null) setRights({ key: targetKey, state });
  };
  const rightsPanel = (testId: string, report: boolean) =>
    target !== null && targetConfig !== undefined ? (
      <RightsCheckPanel
        key={targetKey}
        account={targetConfig}
        repo={target.repo}
        onState={report ? onRightsState : undefined}
        testId={testId}
      />
    ) : null;
  const pickFrom = pickAccount ?? chosen?.account ?? accountIds[0] ?? null;

  // The activation preview of the target: which catalog labels it lacks (read only).
  const targetAccount = target?.account ?? null;
  const targetRepo = target?.repo ?? null;
  useEffect(() => {
    if (targetAccount === null || targetRepo === null || targetKey === null) return;
    let live = true;
    activationPreview(targetAccount, targetRepo).then(
      (value) => {
        if (live) setPreview({ key: targetKey, value });
      },
      () => {
        if (live) setPreview({ key: targetKey, value: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [targetAccount, targetRepo, targetKey, previewRound]);

  // The Gitoodo section of AGENTS.md in the target's local copy and the installed skill (#569);
  // both read only, again after every action.
  useEffect(() => {
    if (targetAccount === null || targetRepo === null || targetKey === null) return;
    let live = true;
    setupAgentsMdStatus(targetAccount, targetRepo).then(
      (value) => {
        if (live) setAgents({ key: targetKey, value });
      },
      () => {
        // No clone of the repo yet, or unreadable: the step stays open.
        if (live) setAgents({ key: targetKey, value: null });
      },
    );
    return () => {
      live = false;
    };
  }, [targetAccount, targetRepo, targetKey, previewRound]);
  useEffect(() => {
    let live = true;
    skillCatalog(skillTarget).then(
      (catalog) => {
        if (live) setSkill(workerSeesSkill(catalog));
      },
      () => {
        if (live) setSkill(null);
      },
    );
    return () => {
      live = false;
    };
  }, [previewRound, skillTarget]);

  // Repos of the account the user picks from, while no active repo is the target.
  const needRepos = checks !== null && !targetActive && pickFrom !== null;
  const reposOf = pickFrom === null ? undefined : repos[pickFrom];
  useEffect(() => {
    if (!needRepos || reposOf !== undefined) return;
    let live = true;
    listRepos(pickFrom).then(
      (list) => {
        if (live) setRepos((r) => ({ ...r, [pickFrom]: list }));
      },
      () => {
        if (live) setRepos((r) => ({ ...r, [pickFrom]: "failed" }));
      },
    );
    return () => {
      live = false;
    };
  }, [needRepos, pickFrom, reposOf]);

  // The local-copy step covers the target and every repo adopted with it in this run (#590).
  const copyRepos: readonly CopyRepo[] =
    target !== null && targetActive
      ? [{ account: target.account, repo: target.repo }, ...adopted]
      : adopted;
  const copiesPending =
    checks === null
      ? 0
      : pendingCopies(
          copyRows(adopted, checks.status.active_repos, copySkips, [], targetKey),
          copiesConfirmed,
        );

  const shown = preview !== null && preview.key === targetKey ? preview.value : null;
  const missing = shown !== null && shown !== "failed" ? labelWork(shown) : null;
  const steps =
    checks === null
      ? null
      : deriveSteps({
          status: checks.status,
          accounts: accounts.length,
          needingToken: checks.needingToken.length,
          disabled: settings.disabled_repos,
          target,
          missingLabels: missing,
          dispatcher: checks.dispatcher,
          agentsMd: agents !== null && agents.key === targetKey ? agents.value : null,
          agent: workerAgent,
          copiesPending,
        });
  const current = steps === null ? null : currentStep(steps);
  // A finished step moves the wizard on by itself: when the current step changes, the view
  // follows it again (adjusting state while rendering, not in an effect).
  const [followed, setFollowed] = useState(current);
  if (current !== followed) {
    setFollowed(current);
    setViewed(null);
  }
  const page = current === null ? null : shownStep(current, viewed);

  // While the dispatcher runs without a worker, look again now and then.
  const waiting = steps?.worker === "waiting";
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setInterval(() => {
      dispatcherStatus().then(
        (dispatcher) => {
          setLoaded((l) =>
            l.state === "ready" ? { state: "ready", checks: { ...l.checks, dispatcher } } : l,
          );
        },
        () => undefined,
      );
    }, POLL_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [waiting]);

  // Moving on to another step puts the focus on its heading, so keyboard and screen reader follow.
  const heading = useRef<HTMLHeadingElement>(null);
  const successHeading = useRef<HTMLHeadingElement>(null);
  const lastShown = useRef<string | null>(null);
  const focusKey = current === "success" && viewed === null ? "success" : page;
  useEffect(() => {
    if (focusKey === null) return;
    if (lastShown.current !== null && lastShown.current !== focusKey) {
      if (focusKey === "success") successHeading.current?.focus();
      else heading.current?.focus();
    }
    lastShown.current = focusKey;
  }, [focusKey]);

  const recheck = () => {
    setLoaded({ state: "loading" });
    setRepos({});
    setPreviewRound((r) => r + 1);
    refresh();
    recheckAgent();
  };

  /** Runs one step's action; afterwards every check runs again. */
  const run = (step: SetupStep | "mode", action: Promise<unknown>, fallback: MessageKey) => {
    setBusy(step);
    setErrors((e) => ({ ...e, [step]: undefined }));
    action.then(
      () => {
        setBusy(null);
        setPreviewRound((r) => r + 1);
        refresh();
      },
      (err: unknown) => {
        setBusy(null);
        setErrors((e) => ({ ...e, [step]: failure(err, fallback) }));
        refresh();
      },
    );
  };

  const save = (next: Settings): Promise<void> =>
    saveSettings(next).then((saved) => {
      onSaved(saved);
    });

  const installService = () => {
    setNotes([]);
    run(
      "service",
      setupInstallService().then((n) => {
        setNotes(n);
      }),
      "setup.serviceFailed",
    );
  };

  const serviceAction = (service: ServiceName, action: ServiceAction) => {
    setNotes([]);
    run(
      "service",
      setupServiceAction(service, action).then((n) => {
        setNotes(n);
        if (action !== "uninstall") settle();
      }),
      "setup.serviceFailed",
    );
  };

  const applyLabelsNow = () => {
    if (shown === null || shown === "failed") return;
    applyLabels(planLabels(shown.to_create, choices), legacyRenames(shown).length > 0);
  };

  const applyLabels = (plan: LabelPlan, rename: boolean) => {
    if (target === null) return;
    const { account, repo } = target;
    run(
      "labels",
      // Legacy names first (#591, #567): they become the catalog labels instead of getting
      // English duplicates beside them.
      (rename
        ? migrateLabels(account, repo, true).then((renamed) => {
            // A legacy name whose catalog name exists too is left alone (`exists`), not an error.
            if (renamed.some((r) => r.error !== null && r.error !== LABEL_EXISTS)) {
              throw new Error("rename failed");
            }
          })
        : Promise.resolve()
      )
        .then(() =>
          Object.keys(plan.mapping).length > 0 ? setupMapLabels(plan.mapping) : undefined,
        )
        .then(() => (plan.create.length > 0 ? setupCreateLabels(account, repo) : 0))
        .then(() => {
          setChoices({});
        }),
      "setup.labelsFailed",
    );
  };

  // Several repos at once (#590): labels (legacy renamed, missing created) and switching on,
  // one after the other with the backlog choice of the repo step; settings are saved once.
  const adoptMany = async (
    account: string,
    list: readonly string[],
    backlog: Backlog,
    report: (repo: string, state: BulkState) => void,
  ) => {
    setBusy("repo");
    try {
      const stored = await repoStates(account);
      let disabled = settings.disabled_repos;
      for (const repo of list) {
        report(repo, "working");
        try {
          const renamed = await migrateLabels(account, repo, true);
          if (renamed.some((r) => r.error !== null && r.error !== LABEL_EXISTS)) {
            throw new Error("labels");
          }
          // Missing catalog labels too, as the preview above the button said (#591).
          await setupCreateLabels(account, repo);
          const plan = planRepoState(disabled, stored, account, repo, "active");
          if (plan.rule === "active" && !writes(stored[repo])) {
            await adoptRepo(account, repo, plan.rule, backlog);
          } else if (plan.rule !== null) {
            await setRepoState(account, repo, plan.rule);
          }
          // The worker account's access, set up on the forge (#380).
          if (plan.rule === "active") await prepareActivated(account, repo);
          if (plan.disabled !== null) disabled = plan.disabled;
          report(repo, "done");
          // Its local copy is offered in the next step; a new repo opens that step again.
          setAdopted((a) =>
            a.some((r) => r.account === account && r.repo === repo) ? a : [...a, { account, repo }],
          );
          setCopiesConfirmed(false);
        } catch {
          report(repo, "failed");
        }
      }
      if (disabled !== settings.disabled_repos)
        await save({ ...settings, disabled_repos: disabled });
    } finally {
      setBusy(null);
      setPreviewRound((r) => r + 1);
      refresh();
    }
  };

  // A repo that starts writing first shows what it would write and asks about its backlog
  // (#598); `backlog` is that confirmed choice.
  const activateRepo = (backlog: Backlog) => {
    if (target === null) return;
    const { account, repo } = target;
    run(
      "repo",
      repoStates(account).then(async (stored) => {
        const plan = planRepoState(settings.disabled_repos, stored, account, repo, "active");
        const first = plan.rule !== null && writes(plan.rule) && !writes(stored[repo]);
        if (plan.rule === "active" && first) {
          await adoptRepo(account, repo, plan.rule, backlog);
        } else if (plan.rule !== null) {
          await setRepoState(account, repo, plan.rule);
        }
        if (plan.rule === "active") void prepareActivated(account, repo);
        if (plan.disabled !== null) await save({ ...settings, disabled_repos: plan.disabled });
      }),
      "setup.repoFailed",
    );
  };

  const writeAgents = () => {
    if (target === null) return;
    run("agent", setupWriteAgentsMd(target.account, target.repo), "setup.agentFailed");
  };

  const addSkill = () => {
    run("agent", installSkillPackage(skillTarget, "questions"), "setup.skillFailed");
  };

  // The dispatcher runs as a background service where the build allows it, so it keeps working
  // after the app quits (#601); otherwise the app starts it and says so.
  const startWorker = () => {
    const status = checks?.status;
    const install =
      status !== undefined && status.services_supported && status.dispatcher_service === "missing";
    run(
      "worker",
      (install ? setupServiceAction("dispatcher", "install") : Promise.resolve([])).then(() =>
        setupStartDispatcher(),
      ),
      "setup.workerFailed",
    );
  };

  const switchMode = () => {
    run("mode", save({ ...settings, app_mode: "orchestrator" }), "setup.modeFailed");
  };

  const pickRepo = (account: string, repo: string) => {
    setChosen(repo === "" ? null : { account, repo });
    setChoices({});
    setAdopt(BACKLOG_DEFAULT);
    setAdoptReady(false);
  };

  const errorOf = (step: SetupStep, retry: () => void) =>
    errors[step] === undefined ? null : (
      <ErrorBar
        message={errors[step]}
        actionLabel={t("setup.retry")}
        onAction={retry}
        log
        testId={`setup-${step}-error`}
      />
    );

  /** Create a new repo or adopt one without leaving the assistant (#569). */
  const projects = (
    <div className="setup-repos" data-testid="setup-project">
      <p className="wizard-hint">{t("setup.projectHint")}</p>
      <div className="setup-actions">
        <Button
          variant="secondary"
          onClick={() => {
            onProject("new");
          }}
          disabled={busy !== null}
          data-testid="setup-project-new"
        >
          {t("setup.projectNew")}
        </Button>
        <Button
          variant="secondary"
          onClick={() => {
            onProject("adopt");
          }}
          disabled={busy !== null}
          data-testid="setup-project-adopt"
        >
          {t("setup.projectAdopt")}
        </Button>
      </div>
    </div>
  );

  const body = (step: SetupStep): ReactNode => {
    if (checks === null || steps === null) return null;
    const { status } = checks;
    const tokenRows = tokenAccessRows(status.token_access, accounts);
    switch (step) {
      case "service":
        return (
          <ServiceStep
            status={status}
            state={steps.service}
            busy={busy === "service"}
            notes={notes}
            onInstall={installService}
            onAction={serviceAction}
            onRecheck={recheck}
            error={errorOf("service", installService)}
          >
            {tokenRows.length > 0 && (
              <TokenAccessList testId="setup-token" rows={tokenRows} onChanged={refresh} />
            )}
          </ServiceStep>
        );
      case "account":
        return (
          <AccountStep
            accounts={accounts}
            needingToken={checks.needingToken}
            state={steps.account}
            onAdd={onAddAccount}
            onRenew={onRenew}
            rights={targetActive ? rightsPanel("setup-account", false) : null}
          />
        );
      case "labels":
        return (
          <LabelsStep
            state={steps.labels}
            accounts={accounts}
            target={target}
            picking={!targetActive}
            projects={projects}
            pickFrom={pickFrom}
            repos={reposOf}
            preview={shown}
            choices={choices}
            busy={busy === "labels"}
            error={errorOf("labels", () => {
              applyLabelsNow();
            })}
            onPickAccount={(account) => {
              setPickAccount(account);
              pickRepo(account, "");
            }}
            onPickRepo={pickRepo}
            onRetryRepos={() => {
              if (pickFrom === null) return;
              setRepos((r) =>
                Object.fromEntries(Object.entries(r).filter(([account]) => account !== pickFrom)),
              );
            }}
            onRetryPreview={() => {
              setPreview(null);
              setPreviewRound((r) => r + 1);
            }}
            onChoose={(catalog, existing) => {
              setChoices((c) => ({ ...c, [catalog]: existing }));
            }}
            onApply={() => {
              // The list above already names every label to create: one click applies (#589).
              applyLabelsNow();
            }}
          />
        );
      case "repo":
        return (
          <div className="setup-step__content">
            {targetActive ? (
              <>
                <p className="setup-step__summary" data-testid="setup-repo-summary">
                  {t("setup.repoDone", { repo: target.repo })}
                </p>
                {/* Gitoodo's suggestion from the checks it found (#2137), proposed as a pull request. */}
                <HouseRulesPanel
                  key={keyOf(target)}
                  account={target.account}
                  repo={target.repo}
                  testId="setup-house-rules"
                />
                {/* Starter approval policy in observation mode (#2135), proposed as a pull request. */}
                <ApprovalPolicyPanel
                  key={`${keyOf(target)}\napprovals`}
                  account={target.account}
                  repo={target.repo}
                  testId="setup-approval-policy"
                />
              </>
            ) : (
              <>
                <p className="wizard-hint">{t("setup.repoHint", { label: status.ready_label })}</p>
                {rightsPanel("setup-repo", true)}
                {rightsState === "missing" && (
                  <p className="wizard-hint" data-testid="setup-repo-blocked">
                    {t("rights.activateBlocked")}
                  </p>
                )}
                {target !== null && rightsState !== "missing" && rightsState !== "loading" && (
                  <BacklogChoice
                    // Not the bare repo key: the rights panel beside it already has that one.
                    key={`${keyOf(target)}\nbacklog`}
                    testId="setup-repo-backlog"
                    account={target.account}
                    repo={target.repo}
                    value={adopt}
                    disabled={busy !== null}
                    onChange={setAdopt}
                    onLoaded={setAdoptReady}
                  />
                )}
                <div className="setup-actions">
                  <Button
                    variant="primary"
                    onClick={() => {
                      activateRepo(adopt);
                    }}
                    disabled={
                      busy !== null ||
                      target === null ||
                      !adoptReady ||
                      rightsState === "missing" ||
                      rightsState === "loading"
                    }
                    data-testid="setup-repo-activate"
                  >
                    {busy === "repo"
                      ? t("setup.working")
                      : t("setup.backlogConfirm", { repo: target?.repo ?? "" })}
                  </Button>
                </div>
              </>
            )}
            {!targetActive && projects}
            {target !== null && rightsState !== "missing" && (
              <BulkAdopt
                account={target.account}
                exclude={[target.repo]}
                disabled={busy !== null}
                onRun={(list, backlog, report) => adoptMany(target.account, list, backlog, report)}
              />
            )}
            <div className="setup-repos" data-testid="setup-repos">
              <p className="wizard-hint">{t("repoDetail.assistantReposHint")}</p>
              <Button variant="secondary" onClick={onRepos} data-testid="setup-repos-open">
                {t("repoDetail.assistantRepos")}
                <Icon name="chevron" />
              </Button>
            </div>
            {errorOf("repo", () => {
              activateRepo(adopt);
            })}
          </div>
        );
      case "local":
        return (
          <div className="setup-step__content">
            {steps.local === "done" && target !== null ? (
              <p className="setup-step__summary" data-testid="setup-local-summary">
                {t("setup.localDone", { repo: target.repo })}
              </p>
            ) : (
              <p className="wizard-hint">{t("setup.localHint")}</p>
            )}
            {copyRepos.length > 0 && (
              <LocalCopies
                repos={copyRepos}
                required={targetActive ? targetKey : null}
                copies={status.active_repos}
                skipped={copySkips}
                confirmed={copiesConfirmed}
                testId="setup-local"
                onSkipped={setCopySkips}
                onConfirmed={() => {
                  setCopiesConfirmed(true);
                }}
                onChanged={() => {
                  setPreviewRound((r) => r + 1);
                  refresh();
                }}
              />
            )}
          </div>
        );
      case "agent":
        return (
          <AgentStep
            state={steps.agent}
            agentsMd={agents !== null && agents.key === targetKey ? agents.value : null}
            skill={skill}
            repo={target?.repo ?? ""}
            busy={busy === "agent"}
            onWrite={writeAgents}
            onSkill={addSkill}
            error={errorOf("agent", writeAgents)}
          />
        );
      case "worker":
        return (
          <>
            <AgentCheckPanel
              check={workerAgent}
              onRecheck={recheckAgent}
              testId="setup-worker-agent"
            />
            <WorkerStep
              status={status}
              state={steps.worker}
              repo={target?.repo ?? ""}
              busy={busy === "worker"}
              onStart={startWorker}
              onRecheck={recheck}
              error={errorOf("worker", startWorker)}
            />
            <ReadinessList
              items={readiness({ ...checks, target, agent: workerAgent })}
              onFix={(fix) => {
                setViewed(fix === current ? null : fix);
              }}
            />
          </>
        );
    }
  };

  const doneCount = steps === null ? 0 : SETUP_STEPS.filter((s) => steps[s] === "done").length;
  const orchestrator = settings.app_mode === "orchestrator";

  return (
    <Page page="setup" title={t("setup.title")} hint={t("setup.hint")} onBack={onBack}>
      {!orchestrator && (
        <div className="setup-notice" data-testid="setup-mode">
          <p className="wizard-hint">{t("setup.modeDirect")}</p>
          <Button
            variant="secondary"
            onClick={switchMode}
            busy={busy !== null}
            data-testid="setup-mode-switch"
          >
            {busy === "mode" ? t("setup.working") : t("setup.modeSwitch")}
          </Button>
          {errors.mode !== undefined && (
            <ErrorBar
              message={errors.mode}
              actionLabel={t("setup.retry")}
              onAction={switchMode}
              testId="setup-mode-error"
            />
          )}
        </div>
      )}
      {loaded.state === "failed" && (
        <ErrorBar
          message={t("setup.checkFailed")}
          actionLabel={t("setup.retry")}
          onAction={recheck}
          log
          testId="setup-load-error"
        />
      )}
      {loaded.state === "loading" && (
        <div className="setup-loading" data-testid="setup-loading">
          <p className="wizard-hint" role="status">
            {t("setup.checking")}
          </p>
          <ol className="setup-steps" aria-hidden="true">
            {SETUP_STEPS.map((step) => (
              <li key={step} className="setup-step setup-step--skeleton">
                <span className="setup-step__marker" />
                <span className="settings-skeleton" />
              </li>
            ))}
          </ol>
        </div>
      )}
      {steps !== null && current !== null && (
        <>
          <div className="setup-progress">
            <p className="wizard-progress__text" role="status" data-testid="setup-progress">
              {t("setup.progress", { done: doneCount, total: SETUP_STEPS.length })}
            </p>
            <Button
              variant="secondary"
              onClick={recheck}
              busy={busy !== null}
              data-testid="setup-recheck"
            >
              <Icon name="sync" />
              {t("setup.recheck")}
            </Button>
          </div>
          {current === "success" && (
            <section
              className="setup-success"
              aria-labelledby="setup-success-title"
              data-testid="setup-success"
            >
              <span className="setup-success__mark" aria-hidden="true">
                <Icon name="check" />
              </span>
              <div className="setup-success__text">
                <h3
                  className="setup-step__title"
                  id="setup-success-title"
                  ref={successHeading}
                  tabIndex={-1}
                >
                  {t("setup.successTitle")}
                </h3>
                <p className="wizard-hint">
                  {t("setup.successHint", { label: checks?.status.ready_label ?? "" })}
                </p>
                {checks !== null && (
                  <ReadinessList
                    items={readiness({ ...checks, target, agent: workerAgent })}
                    onFix={(fix) => {
                      setViewed(fix);
                    }}
                  />
                )}
              </div>
              <Button variant="primary" onClick={onBack} data-testid="setup-success-done">
                {t("setup.successDone")}
              </Button>
            </section>
          )}
          <ol className="setup-stepper" data-testid="setup-steps">
            {SETUP_STEPS.map((step, index) => {
              const state = steps[step];
              const isShown = step === page;
              return (
                <li
                  key={step}
                  className={`setup-stepper__item setup-step--${state}${step === current ? " setup-step--current" : ""}`}
                  data-testid={`setup-step-${step}`}
                >
                  <button
                    type="button"
                    className="setup-stepper__button"
                    aria-current={isShown ? "step" : undefined}
                    disabled={state === "blocked"}
                    onClick={() => {
                      setViewed(step === current ? null : step);
                    }}
                    data-testid={`setup-step-${step}-open`}
                  >
                    <span className="setup-step__marker" aria-hidden="true">
                      {state === "done" ? <Icon name="check" /> : index + 1}
                    </span>
                    <span className="setup-stepper__label">{t(TITLE[step])}</span>
                    <span className="visually-hidden" data-testid={`setup-step-${step}-state`}>
                      {t(STATE[state])}
                    </span>
                  </button>
                </li>
              );
            })}
          </ol>
          {page !== null && (current !== "success" || viewed !== null) && (
            <section
              className={`setup-page setup-page--${steps[page]}`}
              aria-labelledby="setup-page-title"
              data-testid={`setup-page-${page}`}
            >
              <div className="setup-step__head">
                <h3 className="setup-step__title" id="setup-page-title" ref={heading} tabIndex={-1}>
                  {t("setup.pageTitle", {
                    n: SETUP_STEPS.indexOf(page) + 1,
                    total: SETUP_STEPS.length,
                    title: t(TITLE[page]),
                  })}
                </h3>
                <span className="setup-step__state" data-testid="setup-page-state">
                  {t(STATE[steps[page]])}
                </span>
              </div>
              {steps[page] === "blocked" ? (
                <p className="wizard-hint">{t("setup.blockedHint")}</p>
              ) : (
                body(page)
              )}
            </section>
          )}
          {page !== null && (
            <WizardNav
              nav={neighbours(steps, page)}
              blocked={blockedAfter(steps, page)}
              onGo={(step) => {
                setViewed(step === current ? null : step);
              }}
            />
          )}
        </>
      )}
    </Page>
  );
}

const READINESS_OK: Record<ReadinessItem, MessageKey> = {
  classifier: "setup.readyClassifierOk",
  tokens: "setup.readyTokensOk",
  polling: "setup.readyPollingOk",
  clone: "setup.readyCloneOk",
  dispatcherService: "setup.readyDispatcherServiceOk",
  dispatcherRunning: "setup.readyDispatcherRunningOk",
  agent: "setup.readyAgentOk",
};
const READINESS_BAD: Record<ReadinessItem, MessageKey> = {
  classifier: "setup.readyClassifierBad",
  tokens: "setup.readyTokensBad",
  polling: "setup.readyPollingBad",
  clone: "setup.readyCloneBad",
  dispatcherService: "setup.readyDispatcherServiceBad",
  dispatcherRunning: "setup.readyDispatcherRunningBad",
  agent: "setup.readyAgentBad",
};

/** The final check (#601): live state of each item, one fix for each red one. */
function ReadinessList({
  items,
  onFix,
}: {
  readonly items: readonly Readiness[];
  readonly onFix: (step: SetupStep) => void;
}) {
  const ready = items.every((i) => i.ok);
  return (
    <section
      className="setup-readiness"
      aria-labelledby="setup-readiness-title"
      data-testid="setup-readiness"
    >
      <p className="wizard-label" id="setup-readiness-title">
        {ready ? t("setup.readyAll") : t("setup.readyTitle")}
      </p>
      <ul className="setup-readiness__items">
        {items.map((i) => (
          <li
            key={i.item}
            className={`setup-readiness__item setup-readiness__item--${i.ok ? "ok" : "bad"}`}
            data-testid={`setup-readiness-${i.item}`}
            data-ok={i.ok}
          >
            <Icon name={i.ok ? "check" : "close"} />
            <span className="setup-readiness__text">
              {t(i.ok ? READINESS_OK[i.item] : READINESS_BAD[i.item])}
            </span>
            {!i.ok && (
              <Button
                variant="secondary"
                onClick={() => {
                  onFix(i.fix);
                }}
                data-testid={`setup-readiness-${i.item}-fix`}
              >
                {t("setup.readyFix")}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Back and Next of the wizard (#589); a blocked neighbour is not reachable. */
function WizardNav({
  nav,
  blocked,
  onGo,
}: {
  readonly nav: { readonly back: SetupStep | null; readonly next: SetupStep | null };
  /** The following step while it is blocked: Next is off, and the hint says why (#337). */
  readonly blocked: SetupStep | null;
  readonly onGo: (step: SetupStep) => void;
}) {
  const hintId = useId();
  return (
    <div className="setup-nav" data-testid="setup-nav">
      {blocked !== null && (
        <p className="wizard-hint setup-nav__hint" id={hintId} data-testid="setup-nav-hint">
          {t("setup.nextBlocked", { step: t(TITLE[blocked]) })}
        </p>
      )}
      <Button
        variant="secondary"
        onClick={() => {
          if (nav.back !== null) onGo(nav.back);
        }}
        disabled={nav.back === null}
        data-testid="setup-nav-back"
      >
        {t("setup.back")}
      </Button>
      <Button
        variant="secondary"
        onClick={() => {
          if (nav.next !== null) onGo(nav.next);
        }}
        disabled={nav.next === null}
        aria-describedby={blocked !== null ? hintId : undefined}
        data-testid="setup-nav-next"
      >
        {t("setup.next")}
        <Icon name="chevron" />
      </Button>
    </div>
  );
}

function Command({ text, testId }: { readonly text: string; readonly testId: string }) {
  return (
    <code className="setup-command" data-testid={testId}>
      {text}
    </code>
  );
}

function ServiceStep({
  status,
  state,
  busy,
  notes,
  onInstall,
  onAction,
  onRecheck,
  error,
  children,
}: {
  readonly status: SetupStatus;
  readonly state: StepState;
  readonly busy: boolean;
  readonly notes: readonly string[];
  readonly onInstall: () => void;
  readonly onAction: (service: ServiceName, action: ServiceAction) => void;
  readonly onRecheck: () => void;
  readonly error: ReactNode;
  /** Whether the services read each token silently (#369); shown once the CLI is installed. */
  readonly children?: ReactNode;
}) {
  const { classifier } = status;
  if (state === "done" && classifier !== null) {
    return (
      <div className="setup-step__content">
        <p className="setup-step__summary" data-testid="setup-service-summary">
          {t("setup.serviceDone", { version: classifier.version })}
        </p>
        {!classifier.polled && <p className="wizard-hint">{t("setup.servicePolling")}</p>}
        {classifier.errors.length > 0 && (
          <p className="wizard-hint" data-testid="setup-service-errors">
            {t("setup.serviceErrors")}
          </p>
        )}
        <LoginItemsApproval status={status} />
        <ServiceControls status={status} busy={busy} onAction={onAction} />
        <MsixRemovalNote status={status} />
        {children}
        {error}
      </div>
    );
  }
  if (status.cli === null) {
    return (
      <div className="setup-step__content">
        <p className="wizard-hint" data-testid="setup-service-cli-missing">
          {t("setup.cliMissing")}
        </p>
        <div className="setup-actions">
          {status.services_supported && (
            <Button
              variant="primary"
              onClick={onInstall}
              busy={busy}
              aria-busy={busy}
              data-testid="setup-service-install"
            >
              {busy ? t("setup.serviceInstalling") : t("setup.serviceInstall")}
            </Button>
          )}
          <Button variant="secondary" onClick={onRecheck} data-testid="setup-service-recheck">
            {t("setup.recheck")}
          </Button>
        </div>
        {error}
      </div>
    );
  }
  if (status.service === "unsupported" || !status.services_supported) {
    return (
      <div className="setup-step__content">
        <p className="wizard-hint">{t("setup.serviceUnsupported")}</p>
        <Command text="gitoodo classifier" testId="setup-service-command" />
        <div className="setup-actions">
          <Button variant="secondary" onClick={onRecheck} data-testid="setup-service-recheck">
            {t("setup.recheck")}
          </Button>
        </div>
      </div>
    );
  }
  const silent = status.service === "installed";
  // macOS holds the services until Login Items allows them (#594): that approval is the next
  // step, so it comes first and reinstalling becomes the secondary way.
  const approval = status.login_items_approval === true;
  return (
    <div className="setup-step__content">
      {approval ? (
        <LoginItemsApproval status={status} />
      ) : (
        <p className="wizard-hint">{t(silent ? "setup.serviceSilent" : "setup.serviceHint")}</p>
      )}
      <div className="setup-actions">
        <Button
          variant={approval ? "secondary" : "primary"}
          onClick={onInstall}
          busy={busy}
          aria-busy={busy}
          data-testid="setup-service-install"
        >
          {busy
            ? t("setup.serviceInstalling")
            : t(silent ? "setup.serviceRestart" : "setup.serviceInstall")}
        </Button>
      </div>
      <p className="wizard-hint">
        {t("setup.manual")} <Command text="gitoodo service install" testId="setup-service-manual" />
      </p>
      <ServiceControls status={status} busy={busy} onAction={onAction} />
      <MsixRemovalNote status={status} />
      {notes.length > 0 && (
        <ul className="setup-notes" data-testid="setup-service-notes">
          {notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}
      {children}
      {error}
    </div>
  );
}

/**
 * Windows MSIX: removing the package under Settings › Apps cannot run an uninstall step, so a
 * registered service, settings and tokens stay (#1351). Said where the service is set up, with
 * the line that removes everything.
 */
function MsixRemovalNote({ status }: { readonly status: SetupStatus }) {
  if (status.msix_package !== true) return null;
  return (
    <p className="wizard-hint" data-testid="setup-service-msix-remove">
      {t("setup.serviceMsixRemove")}{" "}
      <Command text={UNINSTALL_WINDOWS} testId="setup-service-msix-uninstall" />
    </p>
  );
}

/** The one-line full removal on Windows (scripts/uninstall.ps1, published on the site). */
const UNINSTALL_WINDOWS = "irm https://gitoodo.com/uninstall.ps1 | iex";

/**
 * macOS: the services are login items of the app and wait until the user allows them under
 * System Settings › General › Login Items (#594). One click opens that pane.
 */
function LoginItemsApproval({ status }: { readonly status: SetupStatus }) {
  const [failed, setFailed] = useState(false);
  if (status.login_items_approval !== true) return null;
  return (
    <div data-testid="setup-login-items-approval">
      <p className="wizard-hint">{t("setup.loginItemsApproval")}</p>
      <div className="setup-actions">
        <Button
          variant="primary"
          onClick={() => {
            setFailed(false);
            openLoginItems().catch(() => {
              setFailed(true);
            });
          }}
          data-testid="setup-login-items-open"
        >
          {t("setup.loginItemsOpen")}
        </Button>
      </div>
      {failed && (
        <p className="wizard-hint" role="alert" data-testid="setup-login-items-open-failed">
          {t("setup.loginItemsOpenFailed")}
        </p>
      )}
    </div>
  );
}

/** Follow-up checks after a service action, until a freshly started service answers. */
const SETTLE_DELAYS_MS = [1500, 4000] as const;

const CONTROL_LABEL: Record<ServiceControl, MessageKey> = {
  start: "services.start",
  restart: "services.restart",
  stop: "services.stop",
};

const STATE_LABEL: Record<ServiceState, MessageKey> = {
  running: "services.stateRunning",
  stopped: "services.stateStopped",
  failing: "services.stateFailing",
  outdated: "services.stateOutdated",
  not_installed: "services.stateNotInstalled",
};

/** Version check and start/stop/remove for both services (#355). */
function ServiceControls({
  status,
  busy,
  onAction,
}: {
  readonly status: SetupStatus;
  readonly busy: boolean;
  readonly onAction: (service: ServiceName, action: ServiceAction) => void;
}) {
  const services: readonly { name: ServiceName; registered: boolean; supported: boolean }[] = [
    { name: "classifier", registered: status.service === "installed", supported: true },
    {
      name: "dispatcher",
      registered: status.dispatcher_service === "installed",
      supported: status.dispatcher_service !== "unsupported",
    },
  ];
  return (
    <div className="setup-services">
      <p className="wizard-hint" data-testid="setup-service-versions">
        {t("setup.versions", {
          app: status.app_version,
          cli: status.installed_cli_version ?? "-",
        })}
      </p>
      {status.version_state === "mismatch" && (
        <div className="setup-actions">
          <p className="wizard-hint" data-testid="setup-service-mismatch">
            {t("setup.versionMismatch")}
          </p>
          <Button
            variant="primary"
            onClick={() => {
              onAction("classifier", "install");
            }}
            disabled={busy}
            data-testid="setup-service-reinstall"
          >
            {t("setup.reinstall")}
          </Button>
        </div>
      )}
      {services
        .filter((s) => s.supported)
        .map((s) => (
          <div className="setup-actions" key={s.name}>
            <span>
              {t(s.name === "classifier" ? "setup.svcClassifier" : "setup.svcDispatcher")}
            </span>
            <span className="wizard-hint" data-testid={`setup-${s.name}-state`}>
              {t(STATE_LABEL[serviceState(status, s.name)])}
            </span>
            {[
              ...controlsFor(serviceState(status, s.name)).map(
                (action) => [action, CONTROL_LABEL[action]] as const,
              ),
              ["uninstall", "setup.svcRemove"] as const,
            ].map(([action, label]) => (
              <Button
                key={action}
                variant="secondary"
                onClick={() => {
                  onAction(s.name, action);
                }}
                disabled={busy || !s.registered}
                data-testid={`setup-${s.name}-${action}`}
              >
                {t(label)}
              </Button>
            ))}
            {!s.registered && (
              <Button
                variant="secondary"
                onClick={() => {
                  onAction(s.name, "install");
                }}
                disabled={busy}
                data-testid={`setup-${s.name}-install`}
              >
                {t("setup.serviceInstall")}
              </Button>
            )}
          </div>
        ))}
    </div>
  );
}

function AccountStep({
  accounts,
  needingToken,
  state,
  onAdd,
  onRenew,
  rights,
}: {
  readonly accounts: readonly AccountConfig[];
  readonly needingToken: readonly string[];
  readonly state: StepState;
  readonly onAdd: () => void;
  readonly onRenew: (account: AccountConfig) => void;
  /** The orchestrator rights check of the active target repo (#567). */
  readonly rights: ReactNode;
}) {
  if (state === "done") {
    return (
      <div className="setup-step__content">
        <p className="setup-step__summary" data-testid="setup-account-summary">
          {tp("setup.accountsDone", accounts.length)}
        </p>
        {rights}
      </div>
    );
  }
  const renew = accounts.find((a) => needingToken.includes(a.id));
  return (
    <div className="setup-step__content">
      {renew === undefined ? (
        <>
          <p className="wizard-hint">{t("setup.accountHint")}</p>
          <div className="setup-actions">
            <Button variant="primary" onClick={onAdd} data-testid="setup-account-add">
              <Icon name="plus" />
              {t("setup.accountAdd")}
            </Button>
          </div>
        </>
      ) : (
        <>
          <p className="wizard-hint">{t("setup.accountRenewHint", { account: renew.label })}</p>
          <div className="setup-actions">
            <Button
              variant="primary"
              onClick={() => {
                onRenew(renew);
              }}
              data-testid="setup-account-renew"
            >
              {t("setup.accountRenew")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

function LabelsStep({
  state,
  accounts,
  target,
  picking,
  projects,
  pickFrom,
  repos,
  preview,
  choices,
  busy,
  error,
  onPickAccount,
  onPickRepo,
  onRetryRepos,
  onRetryPreview,
  onChoose,
  onApply,
}: {
  readonly state: StepState;
  readonly accounts: readonly AccountConfig[];
  readonly target: SetupTarget | null;
  /** No active repo yet: the user picks the one to set up. */
  readonly picking: boolean;
  /** Ways to a repo the user has not got yet: create one or adopt one (#569). */
  readonly projects: ReactNode;
  readonly pickFrom: string | null;
  readonly repos: Fetched<readonly string[]> | undefined;
  readonly preview: Fetched<ActivationPreview> | null;
  readonly choices: Readonly<Record<string, string>>;
  readonly busy: boolean;
  readonly error: ReactNode;
  readonly onPickAccount: (account: string) => void;
  readonly onPickRepo: (account: string, repo: string) => void;
  readonly onRetryRepos: () => void;
  readonly onRetryPreview: () => void;
  readonly onChoose: (catalog: string, existing: string) => void;
  readonly onApply: () => void;
}) {
  if (state === "done" && target !== null) {
    return (
      <div className="setup-step__content">
        <p className="setup-step__summary" data-testid="setup-labels-summary">
          {t("setup.labelsDone", { repo: target.repo })}
        </p>
      </div>
    );
  }
  const ready = preview !== null && preview !== "failed" ? preview : null;
  // Labels used as they are and old/new pairs that both stay, beside renames and creations (#591).
  const sum = ready === null ? null : summarize(ready);
  return (
    <div className="setup-step__content">
      <p className="wizard-hint">{t("setup.labelsHint")}</p>
      {picking && (
        <div className="setup-pick">
          {accounts.length > 1 && (
            <label className="wizard-field">
              <span className="wizard-label">{t("setup.accountPick")}</span>
              <select
                className="input"
                value={pickFrom ?? ""}
                disabled={busy}
                onChange={(e) => {
                  onPickAccount(e.target.value);
                }}
                data-testid="setup-labels-account"
              >
                {accounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.label}
                  </option>
                ))}
              </select>
            </label>
          )}
          {repos === undefined && (
            <p className="wizard-hint" role="status" data-testid="setup-repos-loading">
              {t("setup.reposLoading")}
            </p>
          )}
          {repos === "failed" && (
            <ErrorBar
              message={t("setup.reposFailed")}
              actionLabel={t("setup.retry")}
              onAction={onRetryRepos}
              testId="setup-repos-error"
            />
          )}
          {repos !== undefined && repos !== "failed" && repos.length === 0 && (
            <EmptyState data-testid="setup-repos-empty">{t("setup.reposNone")}</EmptyState>
          )}
          {repos !== undefined && repos !== "failed" && repos.length > 0 && pickFrom !== null && (
            <label className="wizard-field">
              <span className="wizard-label">{t("setup.repoPick")}</span>
              <select
                className="input"
                value={target?.account === pickFrom ? target.repo : ""}
                disabled={busy}
                onChange={(e) => {
                  onPickRepo(pickFrom, e.target.value);
                }}
                data-testid="setup-repo-select"
              >
                <option value="">{t("setup.repoPickNone")}</option>
                {repos.map((repo) => (
                  <option key={repo} value={repo}>
                    {repo}
                  </option>
                ))}
              </select>
              <span className="settings-switch__hint">{t("setup.repoPickHint")}</span>
            </label>
          )}
          {projects}
        </div>
      )}
      {target !== null && preview === null && (
        <p className="wizard-hint" role="status" data-testid="setup-preview-loading">
          {t("setup.previewLoading", { repo: target.repo })}
        </p>
      )}
      {target !== null && preview === "failed" && (
        <ErrorBar
          message={t("setup.previewFailed", { repo: target.repo })}
          actionLabel={t("setup.retry")}
          onAction={onRetryPreview}
          log
          testId="setup-preview-error"
        />
      )}
      {target !== null && ready !== null && labelWork(ready) > 0 && (
        <fieldset className="setup-map" data-testid="setup-labels-map" disabled={busy}>
          <legend className="wizard-label">
            {ready.to_create.length > 0
              ? tp("setup.labelsMissing", ready.to_create.length, { repo: target.repo })
              : t("setup.labelsLegacy", { repo: target.repo })}
          </legend>
          {legacyRenames(ready).length > 0 && (
            <div data-testid="setup-labels-renames">
              <p className="settings-switch__hint">{t("setup.labelsRenameHint")}</p>
              <ul className="setup-map__rows">
                {legacyRenames(ready).map((r) => (
                  <li key={r.existing} className="setup-map__row">
                    <span className="setup-map__catalog">
                      <span dir="ltr">
                        <code>{r.existing}</code> → <code>{r.catalog}</code>
                      </span>
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {ready.to_create.length > 0 && (
            <p className="settings-switch__hint">{t("setup.labelsMapHint")}</p>
          )}
          <ul className="setup-map__rows">
            {ready.to_create.map((catalog) => {
              const id = `setup-labels-map-${catalog}`;
              return (
                <li key={catalog} className="setup-map__row">
                  <label className="setup-map__catalog" htmlFor={id}>
                    {catalog}
                  </label>
                  <select
                    id={id}
                    className="input"
                    value={choices[catalog] ?? ""}
                    onChange={(e) => {
                      onChoose(catalog, e.target.value);
                    }}
                    data-testid={id}
                  >
                    <option value="">{t("setup.optionCreate")}</option>
                    {freeLabels(ready.untouched, choices, catalog).map((name) => (
                      <option key={name} value={name}>
                        {t("setup.optionUse", { label: name })}
                      </option>
                    ))}
                  </select>
                </li>
              );
            })}
          </ul>
          {sum !== null && sum.both.length > 0 && (
            <div className="label-preview__group" data-testid="setup-labels-both">
              <p className="label-preview__group-title">{t("setup.groupBoth")}</p>
              <ul className="label-preview__labels">
                {sum.both.map((r) => (
                  <li key={r.existing}>
                    <span dir="ltr">
                      <code>{r.existing}</code> + <code>{r.catalog}</code>
                    </span>
                  </li>
                ))}
              </ul>
              <p className="settings-switch__hint">{t("setup.previewBothHint")}</p>
            </div>
          )}
          {sum !== null && sum.keep.length > 0 && (
            <details className="label-preview__group" data-testid="setup-labels-keep">
              <summary
                className="label-preview__group-title"
                data-testid="setup-labels-keep-toggle"
              >
                {t("setup.groupKeep")} · {sum.keep.length}
              </summary>
              <ul className="label-preview__labels">
                {sum.keep.map((name) => (
                  <li key={name}>
                    <code dir="ltr">{name}</code>
                  </li>
                ))}
              </ul>
            </details>
          )}
          <div className="setup-actions">
            <Button
              variant="primary"
              onClick={onApply}
              busy={busy}
              data-testid="setup-labels-apply"
            >
              {busy
                ? t("setup.working")
                : legacyRenames(ready).length > 0
                  ? t("setup.labelsMigrate")
                  : planLabels(ready.to_create, choices).create.length > 0
                    ? t("setup.labelsCreate")
                    : t("setup.labelsApply")}
            </Button>
          </div>
        </fieldset>
      )}
      {error}
    </div>
  );
}

/** Skill for the agents on this machine and the Gitoodo section of the repo's AGENTS.md (#569). */
function AgentStep({
  state,
  agentsMd,
  skill,
  repo,
  busy,
  onWrite,
  onSkill,
  error,
}: {
  readonly state: StepState;
  readonly agentsMd: AgentsMdState | null;
  /** Whether the skill is installed; `null` while unknown. */
  readonly skill: boolean | null;
  readonly repo: string;
  readonly busy: boolean;
  readonly onWrite: () => void;
  readonly onSkill: () => void;
  readonly error: ReactNode;
}) {
  if (state === "blocked") return null;
  return (
    <div className="setup-step__content">
      {state === "done" ? (
        <>
          <p className="setup-step__summary" data-testid="setup-agent-summary">
            {t("setup.agentDone", { repo })}
          </p>
          <p className="settings-switch__hint" data-testid="setup-agent-commit-worth">
            {t("setup.agentCommitWorth")}
          </p>
        </>
      ) : (
        <>
          <p className="wizard-hint" data-testid="setup-agent-state">
            {t(agentsMd === "outdated" ? "setup.agentOutdated" : "setup.agentHint", { repo })}
          </p>
          <div className="setup-actions">
            <Button
              variant="primary"
              onClick={onWrite}
              busy={busy}
              aria-busy={busy}
              data-testid="setup-agent-write"
            >
              {busy
                ? t("setup.working")
                : t(agentsMd === "outdated" ? "setup.agentUpdate" : "setup.agentWrite")}
            </Button>
          </div>
          <p className="settings-switch__hint">{t("setup.agentNoCommit")}</p>
          <p className="settings-switch__hint" data-testid="setup-agent-commit-worth">
            {t("setup.agentCommitWorth")}
          </p>
        </>
      )}
      {skill === true ? (
        <p className="wizard-hint" data-testid="setup-agent-skill-done">
          {t("setup.skillDone")}
        </p>
      ) : (
        <div className="setup-repos" data-testid="setup-agent-skill">
          <p className="wizard-hint">{t("setup.skillHint")}</p>
          <Button
            variant="secondary"
            onClick={onSkill}
            busy={busy}
            data-testid="setup-agent-skill-install"
          >
            {t("setup.skillInstall")}
          </Button>
        </div>
      )}
      <DesktopOffer testId="setup-agent-desktop" />
      {error}
    </div>
  );
}

function WorkerStep({
  status,
  state,
  repo,
  busy,
  onStart,
  onRecheck,
  error,
}: {
  readonly status: SetupStatus;
  readonly state: StepState;
  readonly repo: string;
  readonly busy: boolean;
  readonly onStart: () => void;
  readonly onRecheck: () => void;
  readonly error: ReactNode;
}) {
  if (state === "done") {
    return (
      <div className="setup-step__content">
        <p className="setup-step__summary" data-testid="setup-worker-summary">
          {t("setup.workerDone")}
        </p>
      </div>
    );
  }
  if (state === "waiting") {
    return (
      <div className="setup-step__content">
        <p className="setup-step__summary">{t("setup.workerRunning")}</p>
        <p className="wizard-hint" data-testid="setup-worker-waiting">
          {t("setup.workerWaiting", { label: status.ready_label, repo })}
        </p>
        <p className="setup-waiting" role="status">
          <span className="setup-waiting__dot" aria-hidden="true" />
          {t("setup.workerPolling")}
        </p>
      </div>
    );
  }
  if (!status.dispatcher_supported) {
    return (
      <div className="setup-step__content">
        <p className="wizard-hint" data-testid="setup-worker-unsupported">
          {t("setup.workerUnsupported")}
        </p>
        <div className="setup-actions">
          <Button variant="secondary" onClick={onRecheck} data-testid="setup-worker-recheck">
            {t("setup.recheck")}
          </Button>
        </div>
      </div>
    );
  }
  return (
    <div className="setup-step__content">
      <p className="wizard-hint">{t("setup.workerHint", { label: status.ready_label })}</p>
      <div className="setup-actions">
        <Button
          variant="primary"
          onClick={onStart}
          busy={busy}
          aria-busy={busy}
          data-testid="setup-worker-start"
        >
          {busy ? t("setup.workerStarting") : t("setup.workerStart")}
        </Button>
      </div>
      <p className="wizard-hint">
        {t("setup.manual")} <Command text="gitoodo dispatcher" testId="setup-worker-manual" />
      </p>
      {error}
    </div>
  );
}
